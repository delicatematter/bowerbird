use std::fs::File;
use std::io::{BufReader, Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::time::Instant;

use bowerbird_core::plugin::{Container, ContainerReader, Picture, ReadFailure, unchecked};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::avi;

/// Matroska, MP4 and AVI headers. Proves the container, not that every frame
/// decodes: archive checksums and torrent piece hashes cover truncation.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeaderReader;

impl ContainerReader for HeaderReader {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let path = path.to_path_buf();
        async move {
            // Both parsers trust the file more than they should (`matroska` asserts on a
            // bad SeekHead); in a blocking task a panic is a JoinError, not a crash.
            tokio::task::spawn_blocking(move || {
                let started = Instant::now();
                let read = read_headers(&path);
                tracing::debug!(path = %path.display(), ms = started.elapsed().as_millis(),
                    "read a container's headers");
                read
            })
            .await
            .unwrap_or_else(|error| {
                Err(ReadFailure::unreadable(format!(
                    "the header parser gave up: {error}"
                )))
            })
        }
        .boxed()
    }
}

fn read_headers(path: &Path) -> Result<Option<Container>, ReadFailure> {
    if unchecked(path).is_some() {
        return Ok(None);
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let matroska = matches!(extension.as_str(), "mkv" | "mk3d" | "webm");
    let avi = matches!(extension.as_str(), "avi" | "divx");
    let cannot_open = |error: std::io::Error| {
        ReadFailure::cannot_open(format!("reading {}: {error}", path.display()))
    };
    let mut file = File::open(path).map_err(cannot_open)?;
    let invalid = |format: &str, error: &dyn std::fmt::Display| {
        ReadFailure::unreadable(format!("not a readable {format} file: {error}"))
    };
    if avi {
        let head = read_at(&mut file, 0, avi::HEAD).map_err(cannot_open)?;
        return avi::read(&head)
            .map(Some)
            .map_err(|error| invalid("AVI", &error));
    }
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
    let size = file.metadata().map_err(cannot_open)?.len();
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

/// Up to `length` bytes from `start`: fewer at the end of the file.
fn read_at(file: &mut File, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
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
                container.ids.imdb_id = bowerbird_core::title::imdb_id(value);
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

    use bowerbird_core::Resolution;
    use bowerbird_core::plugin::Unchecked;

    use super::*;

    const SYNTHETIC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/synthetic");

    #[tokio::test]
    async fn reads_a_tiny_matroska_file() {
        let path = Path::new(SYNTHETIC).join("film-1h52m-1920x800.mkv");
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

    const REAL: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/real");

    /// The video track's picture size, from recorded header bytes.
    #[tokio::test]
    async fn reads_the_picture_of_real_headers() {
        let cases = [
            ("film-2160p-head.mkv", 3840, 1608, Resolution::P2160),
            ("sample-head.mp4", 1920, 1080, Resolution::P1080),
        ];
        for (file, width, height, resolution) in cases {
            let container = HeaderReader
                .read(&Path::new(REAL).join(file))
                .await
                .unwrap()
                .unwrap();
            let picture = container.picture.unwrap();
            assert_eq!(picture, Picture { width, height }, "{file}");
            assert_eq!(picture.resolution(), resolution, "{file}");
        }
    }

    /// Cut short before the video track ends: an error, never a guessed picture.
    #[tokio::test]
    async fn refuses_a_truncated_header() {
        let dir = tempfile::tempdir().unwrap();
        for (file, keep) in [
            ("film-2160p-head.mkv", 460),
            ("sample-head.mp4", 400),
        ] {
            let bytes = std::fs::read(Path::new(REAL).join(file)).unwrap();
            let cut = dir.path().join(file);
            std::fs::write(&cut, &bytes[..keep]).unwrap();
            let why = HeaderReader.read(&cut).await.map(|_| ()).map_err(|f| f.why);
            assert_eq!(why, Err(Unchecked::Unreadable), "{file}");
        }
    }

    /// Each fixture under another container's name, and a file that is not there (#797).
    #[tokio::test]
    async fn says_why_a_file_was_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let avi = std::fs::read(Path::new(SYNTHETIC).join("film-1h52m-720x304.avi")).unwrap();
        let mkv = std::fs::read(Path::new(REAL).join("film-2160p-head.mkv")).unwrap();
        let mp4 = std::fs::read(Path::new(REAL).join("sample-head.mp4")).unwrap();
        for (name, bytes) in [("film.mkv", &mp4), ("film.mp4", &avi), ("film.avi", &mkv)] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let why = HeaderReader
                .read(&path)
                .await
                .map(|_| ())
                .map_err(|f| f.why);
            assert_eq!(why, Err(Unchecked::Unreadable), "{name}");
        }
        let gone = HeaderReader.read(&dir.path().join("gone.mkv")).await;
        assert_eq!(gone.unwrap_err().why, Unchecked::CannotOpen);
    }

    #[tokio::test]
    async fn reads_the_title_and_ids_written_into_a_matroska_file() {
        let path = Path::new(SYNTHETIC).join("die-hard-tagged.mkv");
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
        assert_eq!(error.why, Unchecked::Unreadable, "{error}");
        let mp4 = dir.path().join("film.mp4");
        std::fs::write(&mp4, b"not a video at all").unwrap();
        assert!(HeaderReader.read(&mp4).await.is_err(), "a fake MP4");
        let avi = dir.path().join("film.avi");
        std::fs::write(&avi, b"RIFF").unwrap();
        assert!(HeaderReader.read(&avi).await.is_err(), "a fake AVI");
        for (name, bytes) in [
            ("film.iso", &b"CD001"[..]),
            ("film.ts", &[0x47; 188][..]),
            ("film.m2ts", &[0; 192][..]),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(
                HeaderReader.read(&path).await.unwrap(),
                None,
                "{name} is not read"
            );
        }
    }

    #[tokio::test]
    async fn reads_avi_from_disk() {
        let avi = Path::new(SYNTHETIC).join("film-1h52m-720x304.avi");
        let container = HeaderReader.read(&avi).await.unwrap().unwrap();
        assert_eq!(container.duration, Some(Duration::from_secs(6720)));
    }
}
