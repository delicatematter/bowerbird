use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use bowerbird_core::plugin::{Container, ContainerReader, Picture};
use bowerbird_core::{ErrorKind, OperationError};
use futures::FutureExt as _;
use futures::future::BoxFuture;

/// Matroska and MP4 headers. Proves the container, not that every frame decodes: archive
/// checksums and torrent piece hashes cover truncation.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeaderReader;

impl ContainerReader for HeaderReader {
    fn read<'a>(
        &'a self,
        path: &'a Path,
    ) -> BoxFuture<'a, Result<Option<Container>, OperationError>> {
        let path = path.to_path_buf();
        async move {
            // Both parsers trust the file more than they should (`matroska` asserts on a
            // bad SeekHead); in a blocking task a panic is a JoinError, not a crash.
            tokio::task::spawn_blocking(move || read_headers(&path))
                .await
                .unwrap_or_else(|error| {
                    Err(OperationError::new(
                        ErrorKind::InvalidInput,
                        format!("the header parser gave up: {error}"),
                    ))
                })
        }
        .boxed()
    }
}

fn read_headers(path: &Path) -> Result<Option<Container>, OperationError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let matroska = matches!(extension.as_str(), "mkv" | "mk3d" | "webm");
    let mp4 = matches!(extension.as_str(), "mp4" | "m4v" | "mov");
    if !matroska && !mp4 {
        return Ok(None);
    }
    let file = File::open(path).map_err(|error| {
        OperationError::new(
            ErrorKind::Unavailable,
            format!("opening {}: {error}", path.display()),
        )
    })?;
    let invalid = |format: &str, error: &dyn std::fmt::Display| {
        OperationError::new(
            ErrorKind::InvalidInput,
            format!("not a readable {format} file: {error}"),
        )
    };
    if matroska {
        let parsed = matroska::Matroska::open(BufReader::new(file))
            .map_err(|error| invalid("Matroska", &error))?;
        let picture = parsed
            .tracks
            .iter()
            .find_map(|track| match &track.settings {
                matroska::Settings::Video(video) => Some(Picture {
                    width: u32::try_from(video.pixel_width).unwrap_or(u32::MAX),
                    height: u32::try_from(video.pixel_height).unwrap_or(u32::MAX),
                }),
                _ => None,
            });
        let mut container = Container {
            duration: parsed.info.duration,
            picture,
            title: parsed.info.title.clone().and_then(non_empty),
            ..Container::default()
        };
        matroska_tags(&parsed.tags, &mut container);
        return Ok(Some(container));
    }
    let size = file
        .metadata()
        .map_err(|error| {
            OperationError::new(
                ErrorKind::Unavailable,
                format!("reading {}: {error}", path.display()),
            )
        })?
        .len();
    let parsed =
        re_mp4::Mp4::read(BufReader::new(file), size).map_err(|error| invalid("MP4", &error))?;
    let header = &parsed.moov.mvhd;
    // A fragmented MP4 may leave mvhd's duration 0; that is unknown, not a sample.
    let duration = (header.timescale > 0 && header.duration > 0)
        .then(|| {
            std::time::Duration::try_from_secs_f64(
                header.duration as f64 / f64::from(header.timescale),
            )
            .ok()
        })
        .flatten();
    let picture = parsed
        .tracks()
        .values()
        .find(|track| track.kind == Some(re_mp4::TrackKind::Video))
        .map(|track| Picture {
            width: track.width.into(),
            height: track.height.into(),
        });
    let mut container = Container {
        duration,
        picture,
        ..Container::default()
    };
    let udta = parsed
        .moov
        .udta
        .as_ref()
        .and_then(|udta| udta.meta.as_ref());
    for meta in [parsed.moov.meta.as_ref(), udta].into_iter().flatten() {
        if let re_mp4::MetaBox::Mdir { ilst: Some(ilst) } = meta {
            mp4_tags(ilst, &mut container);
        }
    }
    Ok(Some(container))
}

fn non_empty(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The first four digits that make a plausible year: `1988`, `1988-07-15`.
fn year(text: &str) -> Option<u16> {
    let digits = text.trim().get(..4)?;
    let year: u16 = digits.parse().ok()?;
    (1870..=2200).contains(&year).then_some(year)
}

/// Matroska's official tag names; a nested SimpleTag is not read.
fn matroska_tags(tags: &[matroska::Tag], container: &mut Container) {
    for simple in tags.iter().flat_map(|tag| &tag.simple) {
        let Some(matroska::TagValue::String(value)) = &simple.value else {
            continue;
        };
        match simple.name.to_ascii_uppercase().as_str() {
            "TITLE" if container.title.is_none() => container.title = non_empty(value.clone()),
            "DATE_RELEASED" | "DATE_RECORDED" | "DATE" if container.year.is_none() => {
                container.year = year(value);
            }
            "IMDB" if container.ids.imdb_id.is_none() => {
                let id = value.trim();
                if id.strip_prefix("tt").is_some_and(|digits| {
                    (7..=9).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
                }) {
                    container.ids.imdb_id = Some(id.to_owned());
                }
            }
            // `movie/603` as the spec writes it, or a bare number.
            "TMDB" if container.ids.tmdb_id.is_none() => {
                let id = value.trim();
                let id = id.strip_prefix("movie/").unwrap_or(id);
                container.ids.tmdb_id = id.parse().ok();
            }
            _ => {}
        }
    }
}

fn mp4_tags(ilst: &re_mp4::IlstBox, container: &mut Container) {
    use re_mp4::Metadata as _;
    if container.title.is_none() {
        container.title = ilst.title().map(|t| t.into_owned()).and_then(non_empty);
    }
    if container.year.is_none() {
        container.year = ilst
            .items
            .get(&re_mp4::MetadataKey::Year)
            .and_then(|item| year(&String::from_utf8_lossy(&item.data.data)));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bowerbird_stubs::mkv;

    use super::*;

    #[tokio::test]
    async fn reads_a_tiny_matroska_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, mkv::tiny(Duration::from_secs(6720), 1920, 800)).unwrap();
        let container = HeaderReader.read(&path).await.unwrap().unwrap();
        assert_eq!(
            container,
            Container {
                duration: Some(Duration::from_secs(6720)),
                picture: Some(Picture {
                    width: 1920,
                    height: 800
                }),
                ..Container::default()
            }
        );
    }

    #[tokio::test]
    async fn reads_the_title_and_ids_written_into_a_matroska_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stirb.langsam.mkv");
        let tags = [
            ("DATE_RELEASED", "1988-07-15"),
            ("IMDB", "tt0095016"),
            ("TMDB", "movie/562"),
        ];
        let bytes = mkv::tagged(Duration::from_secs(7920), 1920, 1080, "Die Hard", &tags);
        std::fs::write(&path, bytes).unwrap();
        let container = HeaderReader.read(&path).await.unwrap().unwrap();
        assert_eq!(container.title.as_deref(), Some("Die Hard"));
        assert_eq!(container.year, Some(1988));
        assert_eq!(container.ids.imdb_id.as_deref(), Some("tt0095016"));
        assert_eq!(container.ids.tmdb_id, Some(562));
        assert_eq!(container.duration, Some(Duration::from_secs(7920)));
    }

    #[tokio::test]
    async fn refuses_what_is_not_its_container_and_skips_others() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("film.mkv");
        std::fs::write(&fake, b"not a video at all").unwrap();
        let error = HeaderReader.read(&fake).await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{error}");
        let mp4 = dir.path().join("film.mp4");
        std::fs::write(&mp4, b"not a video at all").unwrap();
        assert!(HeaderReader.read(&mp4).await.is_err(), "a fake MP4");
        let avi = dir.path().join("film.avi");
        std::fs::write(&avi, b"RIFF").unwrap();
        assert_eq!(
            HeaderReader.read(&avi).await.unwrap(),
            None,
            "AVI is not read"
        );
    }
}
