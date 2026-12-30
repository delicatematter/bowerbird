//! What a video file says about itself when its name does not: its container's tags and
//! picture, then an `.nfo` beside it. Both are cheap: headers only, and a small text file.

use std::io::Read as _;
use std::path::Path;
use std::sync::LazyLock;

use bowerbird_core::confined;
use bowerbird_core::plugin::{Container, ContainerReader, Picture, ReadFailure};
use bowerbird_core::title::{imdb_id, number_id};
use bowerbird_core::{LibraryPath, Resolution};
use regex::Regex;

use crate::film_matcher::{Clues, regex};
use crate::media_file;
use crate::unmatched::check_path;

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

/// `Ok(None)` for a container the reader does not read. A path leading out of the Media path is
/// not opened.
pub(crate) async fn read(
    reader: &dyn ContainerReader,
    media_path: &Path,
    path: &LibraryPath,
) -> Result<Option<Container>, ReadFailure> {
    let (root, file) = (media_path.to_owned(), media_path.join(path.as_str()));
    let outside = tokio::task::spawn_blocking(move || confined::leads_outside(&root, &file))
        .await
        .unwrap_or(true);
    let read = if outside {
        Err(ReadFailure::cannot_open("it leads out of its media path"))
    } else {
        reader.read(&media_path.join(path.as_str())).await
    };
    if let Err(failure) = &read {
        tracing::debug!(path = %path, why = %failure.why, error = %failure, "reading a container");
    }
    read
}

/// What reading a file's headers found, and its modified time then.
#[derive(Debug, Clone)]
pub struct FileRead {
    pub(crate) found: Result<Option<Container>, ReadFailure>,
    pub(crate) modified: Option<u64>,
}

impl FileRead {
    pub async fn of(reader: &dyn ContainerReader, media_path: &Path, path: &LibraryPath) -> Self {
        if check_path(path).is_err() {
            return Self::failed("not a path inside the media path");
        }
        let metadata = tokio::fs::metadata(media_path.join(path.as_str())).await;
        Self {
            modified: metadata.ok().as_ref().and_then(media_file::modified),
            found: read(reader, media_path, path).await,
        }
    }

    pub(crate) fn failed(message: &str) -> Self {
        Self {
            found: Err(ReadFailure::cannot_open(message)),
            modified: None,
        }
    }

    /// A container that is not read, for tests.
    #[cfg(any(test, feature = "testing"))]
    pub fn unread() -> Self {
        Self {
            found: Ok(None),
            modified: None,
        }
    }
}

/// The resolution the file's picture has, else the name's; unknown when neither says.
pub(crate) fn resolution(
    named: Option<Resolution>,
    container: Option<&Container>,
) -> Option<Resolution> {
    container
        .and_then(|container| container.picture)
        .map(Picture::resolution)
        .or(named)
}

/// The container's word first: an `.nfo` only fills what it lacks. Without a container the
/// `.nfo` may still give clues.
pub(crate) async fn clues(
    container: Option<&Container>,
    media_path: &Path,
    path: &LibraryPath,
) -> Clues {
    let video = media_path.join(path.as_str());
    let mut clues = container
        .map(|container| Clues {
            title: container.title.clone(),
            year: container.year,
            ids: container.ids.clone(),
        })
        .unwrap_or_default();
    let in_folder = path.as_str().contains('/');
    let root = media_path.to_owned();
    let nfo = tokio::task::spawn_blocking(move || nfo_beside(&root, &video, in_folder))
        .await
        .unwrap_or_default();
    clues.title = clues.title.or(nfo.title);
    clues.year = clues.year.or(nfo.year);
    clues.ids.imdb_id = clues.ids.imdb_id.or(nfo.ids.imdb_id);
    clues.ids.tmdb_id = clues.ids.tmdb_id.or(nfo.ids.tmdb_id);
    clues
}

/// `<video stem>.nfo`, else Kodi's `movie.nfo` in the same folder. A film loose at the
/// Media path has no folder of its own, so a `movie.nfo` there would speak for every one.
fn nfo_beside(media_path: &Path, video: &Path, in_folder: bool) -> Clues {
    let movie_nfo = in_folder.then(|| video.with_file_name("movie.nfo"));
    for candidate in std::iter::once(video.with_extension("nfo")).chain(movie_nfo) {
        if confined::leads_outside(media_path, &candidate) {
            continue;
        }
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
    clues.ids.imdb_id = IMDB.captures(text).and_then(|c| imdb_id(&c[1]));
    clues.ids.tmdb_id = TMDB.captures(text).and_then(|c| {
        (1..=3)
            .find_map(|group| c.get(group))
            .and_then(|m| number_id(m.as_str().parse().ok()?))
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
    fn an_nfo_linked_from_outside_the_media_path_is_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let media_path = dir.path().join("films");
        std::fs::create_dir_all(media_path.join("Film")).unwrap();
        let nfo = "<movie><title>Die Hard</title><year>1988</year></movie>";
        let outside = dir.path().join("outside.nfo");
        std::fs::write(&outside, nfo).unwrap();
        std::os::unix::fs::symlink(&outside, media_path.join("Film/film.nfo")).unwrap();
        let linked = nfo_beside(&media_path, &media_path.join("Film/film.mkv"), true);
        assert_eq!(linked, Clues::default());
        std::fs::write(media_path.join("Film/movie.nfo"), nfo).unwrap();
        let beside = nfo_beside(&media_path, &media_path.join("Film/other.mkv"), true);
        assert_eq!(beside.year, Some(1988));
    }

    /// A reader that would answer for any file.
    struct Any;

    impl ContainerReader for Any {
        fn read<'a>(
            &'a self,
            _: &'a Path,
        ) -> std::pin::Pin<
            Box<dyn Future<Output = Result<Option<Container>, ReadFailure>> + Send + 'a>,
        > {
            Box::pin(async { Ok(Some(Container::default())) })
        }
    }

    #[tokio::test]
    async fn a_file_linked_from_outside_the_media_path_is_not_opened() {
        let dir = tempfile::tempdir().unwrap();
        let films = dir.path().join("films");
        std::fs::create_dir_all(&films).unwrap();
        std::fs::write(films.join("film.mkv"), b"film").unwrap();
        std::fs::write(dir.path().join("outside.mkv"), b"film").unwrap();
        std::os::unix::fs::symlink("../outside.mkv", films.join("out.mkv")).unwrap();
        std::os::unix::fs::symlink("film.mkv", films.join("in.mkv")).unwrap();
        for (path, opened) in [("film.mkv", true), ("in.mkv", true), ("out.mkv", false)] {
            let got = read(&Any, &films, &LibraryPath::new(path)).await;
            assert_eq!(got.is_ok(), opened, "{path}");
        }
    }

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
