//! What a film file says about itself when its name places nothing: its container's tags,
//! then an `.nfo` beside it. Both are cheap: headers only, and a small text file.

use std::io::Read as _;
use std::path::Path;
use std::sync::LazyLock;

use bowerbird_core::plugin::ContainerReader;
use regex::Regex;

use crate::film_matcher::{Clues, regex};
use crate::media_file::LibraryPath;

/// Kodi's and Radarr's `.nfo` are XML a few KiB long; anything larger is not one.
const NFO_MAX_BYTES: u64 = 256 * 1024;

static IMDB: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(tt\d{7,9})\b"));
static TMDB: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r#"(?i)(?:<tmdbid>\s*(\d+)\s*</tmdbid>|<uniqueid[^>]*type="tmdb"[^>]*>\s*(\d+)\s*<|themoviedb\.org/movie/(\d+))"#,
    )
});
static TITLE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?is)<movie[^>]*>.*?<title>\s*([^<]+?)\s*</title>"));
static YEAR: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)<year>\s*(\d{4})\s*</year>"));

/// The container's word first: an `.nfo` only fills what it lacks. A container the reader
/// refuses or does not read gives nothing, and the `.nfo` may still.
pub(crate) async fn clues(reader: &dyn ContainerReader, root: &Path, path: &LibraryPath) -> Clues {
    let video = root.join(path.as_str());
    let mut clues = match reader.read(&video).await {
        Ok(Some(container)) => Clues {
            title: container.title,
            year: container.year,
            ids: container.ids,
        },
        Ok(None) => Clues::default(),
        Err(error) => {
            tracing::debug!(path = %path, %error, "reading a container for its tags");
            Clues::default()
        }
    };
    let in_folder = path.as_str().contains('/');
    let nfo = tokio::task::spawn_blocking(move || nfo_beside(&video, in_folder))
        .await
        .unwrap_or_default();
    clues.title = clues.title.or(nfo.title);
    clues.year = clues.year.or(nfo.year);
    clues.ids.imdb_id = clues.ids.imdb_id.or(nfo.ids.imdb_id);
    clues.ids.tmdb_id = clues.ids.tmdb_id.or(nfo.ids.tmdb_id);
    clues
}

/// `<video stem>.nfo`, else Kodi's `movie.nfo` in the same folder. A film loose at the
/// Root has no folder of its own, so a `movie.nfo` there would speak for every one.
fn nfo_beside(video: &Path, in_folder: bool) -> Clues {
    let movie_nfo = in_folder.then(|| video.with_file_name("movie.nfo"));
    for candidate in std::iter::once(video.with_extension("nfo")).chain(movie_nfo) {
        let Ok(file) = std::fs::File::open(&candidate) else {
            continue;
        };
        let mut text = String::new();
        // Not UTF-8 is not an .nfo we read.
        if file.take(NFO_MAX_BYTES).read_to_string(&mut text).is_ok() {
            return parse_nfo(&text);
        }
    }
    Clues::default()
}

/// Ids anywhere in the text (a bare IMDb link is a common `.nfo`), title and year only
/// from Kodi's `<movie>` XML.
pub(crate) fn parse_nfo(text: &str) -> Clues {
    let mut clues = Clues::default();
    clues.ids.imdb_id = IMDB.captures(text).map(|c| c[1].to_owned());
    clues.ids.tmdb_id = TMDB.captures(text).and_then(|c| {
        (1..=3)
            .find_map(|group| c.get(group))
            .and_then(|m| m.as_str().parse().ok())
    });
    clues.title = TITLE.captures(text).map(|c| c[1].to_owned());
    clues.year = YEAR.captures(text).and_then(|c| c[1].parse().ok());
    clues
}

#[cfg(test)]
mod tests {
    use bowerbird_core::ExternalIds;

    use super::*;

    #[test]
    fn reads_an_nfo() {
        let cases = [
            (
                "<?xml version=\"1.0\"?>\n<movie>\n  <title>Die Hard</title>\n  <year>1988</year>\n  \
                 <uniqueid type=\"imdb\">tt0095016</uniqueid>\n  <uniqueid type=\"tmdb\" default=\"true\">562</uniqueid>\n</movie>",
                Clues {
                    title: Some("Die Hard".into()),
                    year: Some(1988),
                    ids: ExternalIds {
                        imdb_id: Some("tt0095016".into()),
                        tmdb_id: Some(562),
                        ..Default::default()
                    },
                },
            ),
            (
                "https://www.imdb.com/title/tt0095016/",
                Clues {
                    ids: ExternalIds {
                        imdb_id: Some("tt0095016".into()),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
            (
                "<movie><tmdbid>562</tmdbid></movie>",
                Clues {
                    ids: ExternalIds {
                        tmdb_id: Some(562),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
            (
                "https://www.themoviedb.org/movie/562-die-hard",
                Clues {
                    ids: ExternalIds {
                        tmdb_id: Some(562),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            ),
            // A show's nfo names no film.
            (
                "<tvshow><title>Severance</title></tvshow>",
                Clues::default(),
            ),
            ("release notes, nothing else", Clues::default()),
        ];
        for (text, expected) in cases {
            assert_eq!(parse_nfo(text), expected, "{text}");
        }
    }
}
