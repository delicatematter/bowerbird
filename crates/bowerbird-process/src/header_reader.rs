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
        return Ok(Some(Container {
            duration: parsed.info.duration,
            picture,
        }));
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
    Ok(Some(Container { duration, picture }))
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
            }
        );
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
