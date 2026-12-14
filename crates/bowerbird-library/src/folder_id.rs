//! An id in a folder name: `[tmdbid-438631]` names the Title outright. The scan reads it,
//! and placing writes it when another Title shares the name and year.

use std::sync::LazyLock;

use bowerbird_core::{ExternalIds, Title};
use regex::Regex;

use crate::film_matcher::regex;

/// The forms Jellyfin, Plex, Radarr and Sonarr write: `[tmdbid-1]`, `[imdbid-tt1]`,
/// `[tvdbid-1]`, `{tmdb-1}`, `{imdb-tt1}`, `{tvdb-1}`.
static FOLDER_ID: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)\s*(?:\[(?P<square>tmdb|imdb|tvdb)id-(?P<square_id>[^\]\s]+)\]|\{(?P<curly>tmdb|imdb|tvdb)-(?P<curly_id>[^}\s]+)\})",
    )
});

/// The folder's name without its id, and the id. The first id counts; any other is
/// dropped from the name. A tag whose value is no id stays in the name.
pub fn read(folder: &str) -> (String, Option<ExternalIds>) {
    let mut ids = None;
    let mut name = String::with_capacity(folder.len());
    let mut from = 0;
    for found in FOLDER_ID.captures_iter(folder) {
        let (Some(kind), Some(value)) = (
            found.name("square").or(found.name("curly")),
            found.name("square_id").or(found.name("curly_id")),
        ) else {
            continue;
        };
        let Some(id) = parse(kind.as_str(), value.as_str()) else {
            continue;
        };
        ids.get_or_insert(id);
        let Some(whole) = found.get(0) else {
            continue;
        };
        name.push_str(&folder[from..whole.start()]);
        from = whole.end();
    }
    name.push_str(&folder[from..]);
    (name.trim().to_owned(), ids)
}

fn parse(kind: &str, value: &str) -> Option<ExternalIds> {
    let number = || value.parse::<u64>().ok().filter(|id| *id > 0);
    Some(match kind.to_ascii_lowercase().as_str() {
        "tmdb" => ExternalIds {
            tmdb_id: Some(number()?),
            ..ExternalIds::default()
        },
        "tvdb" => ExternalIds {
            tvdb_id: Some(number()?),
            ..ExternalIds::default()
        },
        _ => ExternalIds {
            imdb_id: Some(bowerbird_core::title::imdb_id(value)?),
            ..ExternalIds::default()
        },
    })
}

/// ` [tmdbid-1]` for a film, ` [tvdbid-1]` for a show, for a Title that is not its
/// source's first among those sharing its name and year. A show with no TVDB id takes its
/// TMDB id, and either Kind its IMDb id when it has nothing else.
pub fn suffix(title: &Title) -> Option<String> {
    if title.namesakes.is_none_or(|namesakes| namesakes.is_first()) {
        return None;
    }
    let ids = &title.ids;
    let tvdb = ids
        .tvdb_id
        .filter(|_| title.kind.is_show())
        .map(|id| format!("tvdbid-{id}"));
    let id = tvdb
        .or(ids.tmdb_id.map(|id| format!("tmdbid-{id}")))
        .or(ids.imdb_id.as_ref().map(|id| format!("imdbid-{id}")))?;
    Some(format!(" [{id}]"))
}

#[cfg(test)]
mod tests {
    use bowerbird_core::id::TitleId;
    use bowerbird_core::{Kind, Namesakes};

    use super::*;

    fn tmdb(id: u64) -> Option<ExternalIds> {
        Some(ExternalIds {
            tmdb_id: Some(id),
            ..ExternalIds::default()
        })
    }

    fn tvdb(id: u64) -> Option<ExternalIds> {
        Some(ExternalIds {
            tvdb_id: Some(id),
            ..ExternalIds::default()
        })
    }

    fn imdb(id: &str) -> Option<ExternalIds> {
        Some(ExternalIds {
            imdb_id: Some(id.to_owned()),
            ..ExternalIds::default()
        })
    }

    #[test]
    fn reads_each_form_and_leaves_the_name() {
        let cases = [
            ("Dune (2021) [tmdbid-438631]", "Dune (2021)", tmdb(438_631)),
            (
                "Dune (2021) [imdbid-tt1160419]",
                "Dune (2021)",
                imdb("tt1160419"),
            ),
            (
                "The Show (2019) [tvdbid-81189]",
                "The Show (2019)",
                tvdb(81_189),
            ),
            ("Dune (2021) {tmdb-438631}", "Dune (2021)", tmdb(438_631)),
            (
                "Dune (2021) {imdb-tt1160419}",
                "Dune (2021)",
                imdb("tt1160419"),
            ),
            (
                "The Show (2019) {tvdb-81189}",
                "The Show (2019)",
                tvdb(81_189),
            ),
            ("Dune (2021) [TMDBID-438631]", "Dune (2021)", tmdb(438_631)),
            ("Dune (2021) {Tmdb-438631}", "Dune (2021)", tmdb(438_631)),
            // The first counts; the second leaves the name too.
            (
                "Dune (2021) {imdb-tt1160419} {tmdb-438631}",
                "Dune (2021)",
                imdb("tt1160419"),
            ),
            ("Dune (2021)", "Dune (2021)", None),
            (
                "Dune (2021) [tmdbid-dune]",
                "Dune (2021) [tmdbid-dune]",
                None,
            ),
            ("Dune (2021) [tmdbid-0]", "Dune (2021) [tmdbid-0]", None),
        ];
        for (folder, name, ids) in cases {
            assert_eq!(read(folder), (name.to_owned(), ids), "{folder}");
        }
    }

    fn title(kind: Kind, ids: ExternalIds, namesakes: Option<Namesakes>) -> Title {
        Title {
            id: TitleId::generate(),
            kind,
            name: "Dune".into(),
            year: Some(2021),
            ids,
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
            namesakes,
        }
    }

    #[test]
    fn only_a_later_namesake_gets_an_id_and_it_reads_back() {
        let all = ExternalIds {
            tmdb_id: Some(2),
            imdb_id: Some("tt0000003".into()),
            tvdb_id: Some(4),
        };
        let second = Some(Namesakes { place: 2, of: 2 });
        let first = Some(Namesakes { place: 1, of: 2 });
        let cases = [
            (Kind::Film, all.clone(), second, Some(" [tmdbid-2]")),
            (Kind::Show, all.clone(), second, Some(" [tvdbid-4]")),
            (
                Kind::Anime,
                tmdb(2).unwrap_or_default(),
                second,
                Some(" [tmdbid-2]"),
            ),
            (
                Kind::Film,
                imdb("tt0000003").unwrap_or_default(),
                second,
                Some(" [imdbid-tt0000003]"),
            ),
            (Kind::Film, all.clone(), first, None),
            (Kind::Film, all.clone(), None, None),
        ];
        for (kind, ids, namesakes, expected) in cases {
            let title = title(kind, ids, namesakes);
            let written = suffix(&title);
            assert_eq!(written.as_deref(), expected, "{kind} {namesakes:?}");
            if let Some(written) = written {
                let (name, ids) = read(&format!("Dune (2021){written}"));
                assert_eq!(name, "Dune (2021)");
                let ids = ids.unwrap_or_default();
                let back = ids.tmdb_id.is_some_and(|id| title.ids.tmdb_id == Some(id))
                    || ids.tvdb_id.is_some_and(|id| title.ids.tvdb_id == Some(id))
                    || ids.imdb_id.is_some() && ids.imdb_id == title.ids.imdb_id;
                assert!(back, "{written} reads back as {ids:?}");
            }
        }
    }
}
