use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::time::Instant;

#[cfg(test)]
use bowerbird_core::plugin::Picture;
use bowerbird_core::plugin::{Container, ContainerReader, ReadFailure, unchecked};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::bounded_file::BoundedFile;
use crate::{avi, matroska, mp4};

/// Matroska, MP4 and AVI headers. Proves the container, not that every frame decodes: archive checksums and torrent piece hashes cover truncation.
#[derive(Debug, Clone, Copy, Default)]
pub struct HeaderReader;

impl ContainerReader for HeaderReader {
    fn read<'a>(&'a self, path: &'a Path) -> BoxFuture<'a, Result<Option<Container>, ReadFailure>> {
        let path = path.to_path_buf();
        async move {
            // A panic here is a bug of ours on a bad file: a JoinError, read as unreadable.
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
    let mut file = BoundedFile::new(file).map_err(cannot_open)?;
    if matroska {
        return matroska::read(&mut file)
            .map(Some)
            .map_err(|error| invalid("Matroska", &error));
    }
    mp4::read(&mut file)
        .map(Some)
        .map_err(|error| invalid("MP4", &error))
}

/// Up to `length` bytes from `start`: fewer at the end of the file.
fn read_at(file: &mut File, start: u64, length: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(length).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(crate) fn non_empty(text: String) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The first four digits that make a plausible year: `1988`, `1988-07-15`.
pub(crate) fn year(text: &str) -> Option<u16> {
    let digits = text.trim().get(..4)?;
    let year: u16 = digits.parse().ok()?;
    (1870..=2200).contains(&year).then_some(year)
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

    /// An EBML element header with an 8-byte size.
    fn ebml(id: &[u8], size: u64) -> Vec<u8> {
        let mut header = id.to_vec();
        header.push(0x01);
        header.extend_from_slice(&size.to_be_bytes()[1..]);
        header
    }

    /// The three files of #853 that aborted the process through `matroska` and `re_mp4`.
    #[tokio::test]
    async fn refuses_headers_whose_sizes_would_abort_the_process() {
        // An Info whose SegmentUID claims 2^52 bytes.
        let mut small_mkv = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80];
        small_mkv.extend([0x18, 0x53, 0x80, 0x67, 0xFF]);
        small_mkv.extend([0x15, 0x49, 0xA9, 0x66, 0x8A]);
        small_mkv.extend(ebml(&[0x73, 0xA4], 1 << 52));
        small_mkv.extend([0; 5]);
        assert_eq!(small_mkv.len(), 30);

        // 4 MB of ChapterAtom inside ChapterAtom.
        let depth = (4 << 20) / 9;
        let mut nested_mkv = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80];
        nested_mkv.extend([0x18, 0x53, 0x80, 0x67, 0xFF]);
        nested_mkv.extend(ebml(&[0x10, 0x43, 0xA7, 0x70], 9 * depth + 9));
        nested_mkv.extend(ebml(&[0x45, 0xB9], 9 * depth));
        for level in 1..=depth {
            nested_mkv.extend(ebml(&[0xB6], 9 * (depth - level)));
        }

        // A meta whose hdlr's largesize claims 2^52 bytes.
        let mut mp4 = Vec::new();
        mp4.extend(b"\0\0\0\x14ftypisom\0\0\x02\0isom");
        mp4.extend(b"\0\0\0\x38moov\0\0\0\x30meta\0\0\0\0\0\0\0\x01hdlr");
        mp4.extend((1u64 << 52).to_be_bytes());
        mp4.extend([0; 20]);
        assert_eq!(mp4.len(), 76);

        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in [
            ("small.mkv", small_mkv),
            ("nested.mkv", nested_mkv),
            ("hdlr.mp4", mp4),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let why = HeaderReader
                .read(&path)
                .await
                .map(|_| ())
                .map_err(|f| f.why);
            assert_eq!(why, Err(Unchecked::Unreadable), "{name}");
        }
    }

    /// Every cut of a real head is refused; random damage ends in a value, never an abort.
    #[test]
    fn cut_or_damaged_headers_end_in_a_value() {
        type Reader = fn(&mut BoundedFile<std::io::Cursor<Vec<u8>>>) -> Result<Container, String>;
        let read = |reader: Reader, bytes: &[u8]| {
            let mut file = BoundedFile::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
            reader(&mut file)
        };
        let fixtures: [(&str, Reader); 4] = [
            ("real/film-2160p-head.mkv", matroska::read),
            ("real/sample-head.mp4", mp4::read),
            ("synthetic/die-hard-tagged.mkv", matroska::read),
            ("synthetic/film-1h52m-1920x800.mkv", matroska::read),
        ];
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let fixtures_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for (file, reader) in fixtures {
            let whole = std::fs::read(fixtures_dir.join(file)).unwrap();
            assert!(read(reader, &whole).is_ok(), "{file}");
            for end in 0..whole.len() {
                let cut = read(reader, &whole[..end]);
                if file.starts_with("real/") {
                    assert!(cut.is_err(), "{file} cut at {end}");
                }
            }
            for _ in 0..3000 {
                let mut damaged = whole.clone();
                for _ in 0..=random() % 8 {
                    let at = (random() % damaged.len() as u64) as usize;
                    damaged[at] = match random() % 4 {
                        // A size's length marker, or all ones.
                        0 => 0x01,
                        1 => 0xFF,
                        _ => random() as u8,
                    };
                }
                let _ = read(reader, &damaged);
            }
        }
    }
}
