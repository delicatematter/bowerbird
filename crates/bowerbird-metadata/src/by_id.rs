//! A search typed as one external id, or a TheTVDB link by slug:
//! `metadata_search` answers that Title alone, never a search by name.

use bowerbird_core::title::number_id;
use bowerbird_core::{ExternalIds, Kind};

/// An id read from search text.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SearchedId {
    /// The Kind the id itself names: a TMDB link's `movie` or `tv`, TheTVDB's show.
    kind: Option<Kind>,
    pub(crate) ids: ExternalIds,
    /// From `thetvdb.com/series/<slug>`: `ids` is empty until the source reads it.
    pub(crate) slug: Option<String>,
}

impl SearchedId {
    /// The Kinds to look in, in order; none when the asked Kind is not the id's. An IMDb id
    /// does not say its Kind, so without one it is a film, then a show. A bare TMDB number
    /// is a film: TMDB numbers films and shows apart.
    pub(crate) fn kinds(&self, asked: Option<Kind>) -> Vec<Kind> {
        match (self.kind, asked) {
            (Some(own), Some(asked)) if own != asked => Vec::new(),
            (Some(kind), _) | (None, Some(kind)) => vec![kind],
            (None, None) if self.ids.imdb_id.is_some() => vec![Kind::Film, Kind::Show],
            (None, None) => vec![Kind::Film],
        }
    }
}

/// `tt0000001`; `imdb:`, `tmdb:` or `tvdb:` and a number; or an IMDb, TMDB or TheTVDB link
/// that holds the number or a show's slug. `None` for anything else, which is a name.
pub(crate) fn searched_id(text: &str) -> Option<SearchedId> {
    // TheTVDB's slugs are lowercase, so a typed `A-Name` reads as `a-name`.
    let lower = text.trim().to_ascii_lowercase();
    if let Some(imdb_id) = imdb(&lower) {
        return Some(imdb_of(imdb_id));
    }
    if let Some((prefix, rest)) = lower.split_once(':') {
        let rest = rest.trim();
        match prefix.trim() {
            "imdb" => return bowerbird_core::title::imdb_id(rest).map(imdb_of),
            "tmdb" => return number(rest).map(|id| tmdb(None, id)),
            "tvdb" => return number(rest).map(tvdb),
            _ => {}
        }
    }
    link(&lower)
}

fn link(lower: &str) -> Option<SearchedId> {
    let rest = (lower.strip_prefix("https://"))
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(lower);
    let (host, rest) = rest.split_once('/')?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let rest = rest.split('#').next().unwrap_or_default();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let after = |name: &str| {
        let at = segments.iter().position(|segment| *segment == name)?;
        segments.get(at + 1).copied()
    };
    match host {
        "imdb.com" => after("title").and_then(imdb).map(imdb_of),
        // `/movie/603-a-name`: the number before the name.
        "themoviedb.org" => {
            let leading = |segment: &str| {
                let digits = segment.split('-').next().unwrap_or_default();
                number(digits)
            };
            if let Some(id) = after("movie").and_then(leading) {
                Some(tmdb(Some(Kind::Film), id))
            } else {
                after("tv")
                    .and_then(leading)
                    .map(|id| tmdb(Some(Kind::Show), id))
            }
        }
        // The path, not the characters, says slug or number: a show named by a number has an
        // all-digit slug. Sonarr links by `?tab=series&id=`.
        "thetvdb.com" => match segments.as_slice() {
            ["series", segment, ..] => slug(segment).map(tvdb_slug),
            ["dereferrer", "series", segment, ..] => number(segment).map(tvdb),
            [] | ["index.php"] => {
                let value = |name: &str| {
                    query
                        .split('&')
                        .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
                };
                value("id")
                    .filter(|_| value("tab") == Some("series"))
                    .and_then(number)
                    .map(tvdb)
            }
            _ => None,
        },
        _ => None,
    }
}

/// `tt` and digits, the whole text.
fn imdb(text: &str) -> Option<String> {
    text.strip_prefix("tt")
        .filter(|digits| !digits.starts_with('t'))?;
    bowerbird_core::title::imdb_id(text)
}

fn number(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().and_then(number_id)
}

/// TheTVDB's slugs are lowercase letters, digits and `-`: `1883` and `9-1-1` too.
fn slug(segment: &str) -> Option<&str> {
    let fits = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (segment.bytes().any(|byte| byte != b'-') && segment.bytes().all(fits)).then_some(segment)
}

fn imdb_of(imdb_id: String) -> SearchedId {
    SearchedId {
        kind: None,
        ids: ExternalIds {
            imdb_id: Some(imdb_id),
            ..ExternalIds::default()
        },
        slug: None,
    }
}

fn tmdb(kind: Option<Kind>, tmdb_id: u64) -> SearchedId {
    SearchedId {
        kind,
        ids: ExternalIds {
            tmdb_id: Some(tmdb_id),
            ..ExternalIds::default()
        },
        slug: None,
    }
}

fn tvdb(tvdb_id: u64) -> SearchedId {
    SearchedId {
        kind: Some(Kind::Show),
        ids: ExternalIds {
            tvdb_id: Some(tvdb_id),
            ..ExternalIds::default()
        },
        slug: None,
    }
}

fn tvdb_slug(slug: &str) -> SearchedId {
    SearchedId {
        kind: Some(Kind::Show),
        ids: ExternalIds::default(),
        slug: Some(slug.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<(Option<Kind>, ExternalIds)> {
        searched_id(text).map(|typed| (typed.kind, typed.ids))
    }

    fn slug_of(text: &str) -> Option<String> {
        searched_id(text).and_then(|typed| typed.slug)
    }

    #[test]
    fn ids_and_links_read_as_ids() {
        let imdb = Some((None, imdb_of("tt0900001".to_owned()).ids));
        assert_eq!(read("tt0900001"), imdb);
        assert_eq!(read("  TT900001 "), imdb, "padded as IMDb writes it");
        assert_eq!(read("imdb:tt0900001"), imdb);
        assert_eq!(read("https://www.imdb.com/title/tt0900001/"), imdb);
        assert_eq!(read("imdb.com/title/tt0900001/?ref_=x"), imdb);
        assert_eq!(read("tmdb:900002"), Some((None, tmdb(None, 900002).ids)));
        let film = Some((Some(Kind::Film), tmdb(None, 900002).ids));
        assert_eq!(
            read("https://www.themoviedb.org/movie/900002-a-name?language=en"),
            film
        );
        assert_eq!(read("themoviedb.org/movie/900002"), film);
        assert_eq!(
            read("https://www.themoviedb.org/tv/900003-a-name/season/1"),
            Some((Some(Kind::Show), tmdb(None, 900003).ids))
        );
        let show = Some((Some(Kind::Show), tvdb(900004).ids));
        assert_eq!(read("tvdb: 900004"), show);
        assert_eq!(read("https://thetvdb.com/dereferrer/series/900004"), show);
        assert_eq!(
            read("https://www.thetvdb.com/?tab=series&id=900004&lid=7"),
            show
        );
    }

    /// A show named by a number has a slug of digits; only the path tells it apart.
    #[test]
    fn a_tvdb_link_reads_by_its_path_not_its_characters() {
        for (link, slug) in [
            ("https://thetvdb.com/series/1883", "1883"),
            (
                "https://thetvdb.com/series/9-1-1/seasons/official/1",
                "9-1-1",
            ),
        ] {
            assert_eq!(slug_of(link).as_deref(), Some(slug), "{link}");
            assert_eq!(read(link), Some((Some(Kind::Show), ExternalIds::default())));
        }
        let number = Some((Some(Kind::Show), tvdb(1883).ids));
        assert_eq!(read("thetvdb.com/dereferrer/series/1883"), number);
        assert_eq!(read("thetvdb.com/?id=1883&tab=series"), number);
        assert_eq!(read("thetvdb.com/index.php?tab=series&id=1883"), number);
        assert_eq!(slug_of("thetvdb.com/dereferrer/series/1883"), None);
    }

    #[test]
    fn names_stay_names() {
        for name in [
            "1917",
            "tt",
            "ttx",
            "Tt Twelve",
            "tmdb:",
            "tmdb:0",
            "tmdb: a name",
            "Number: Two",
            "https://thetvdb.com/?tab=episode&seriesid=900004&id=900005",
            "https://example.org/movie/900002",
            "https://www.themoviedb.org/person/900005-a-name",
            "https://thetvdb.com/series/a_name",
            "https://thetvdb.com/series/-",
            "https://thetvdb.com/series/",
            "https://thetvdb.com/movies/a-name",
            "https://thetvdb.com/movies/900004",
            "https://thetvdb.com/dereferrer/series/a-name",
            "https://thetvdb.com/dereferrer/episode/900004",
            "https://thetvdb.com/?tab=series",
            "https://thetvdb.com/?tab=seasonall&id=900004",
            "https://thetvdb.com/search/series/a-name",
            "https://example.org/series/a-name",
        ] {
            assert_eq!(read(name), None, "{name}");
        }
    }

    #[test]
    fn a_tvdb_link_by_slug_reads_as_the_slug_of_a_show() {
        for link in [
            "https://thetvdb.com/series/a-name-2021",
            "https://www.thetvdb.com/series/A-Name-2021/",
            "thetvdb.com/series/a-name-2021/seasons/official/1",
            "https://thetvdb.com/series/a-name-2021#seasons",
        ] {
            assert_eq!(slug_of(link).as_deref(), Some("a-name-2021"), "{link}");
            assert_eq!(read(link), Some((Some(Kind::Show), ExternalIds::default())));
        }
    }

    #[test]
    fn an_asked_kind_overrides_a_bare_number_but_not_the_ids_own() {
        assert_eq!(tmdb(None, 1).kinds(Some(Kind::Show)), [Kind::Show]);
        assert_eq!(tvdb(1).kinds(Some(Kind::Film)), [], "no film has it");
    }
}
