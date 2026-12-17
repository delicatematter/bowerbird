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
use crate::{avi, matroska, mp4, mpeg_ts};

/// Matroska, MP4, AVI and MPEG-TS headers. Proves the container, not that every frame
/// decodes. A file whose container says it is larger than it is reads as cut short.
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
    let mpeg_ts = matches!(extension.as_str(), "ts" | "m2ts" | "mts");
    let cannot_open = |error: std::io::Error| {
        ReadFailure::cannot_open(format!("reading {}: {error}", path.display()))
    };
    let mut file = File::open(path).map_err(cannot_open)?;
    let size = file.metadata().map_err(cannot_open)?.len();
    if size == 0 {
        return Err(ReadFailure::empty());
    }
    let cut_short = |declared: Option<u64>| match declared {
        Some(declared) if declared > size => Err(ReadFailure::cut_short(size, declared)),
        _ => Ok(()),
    };
    let invalid = |format: &str, error: &dyn std::fmt::Display| {
        ReadFailure::unreadable(format!("not a readable {format} file: {error}"))
    };
    if avi {
        let head = read_at(&mut file, 0, avi::HEAD).map_err(cannot_open)?;
        cut_short(avi::declared_end(&head))?;
        return avi::read(&head)
            .map(Some)
            .map_err(|error| invalid("AVI", &error));
    }
    if mpeg_ts {
        let head = read_at(&mut file, 0, mpeg_ts::HEAD).map_err(cannot_open)?;
        // Empty when the head holds the whole file.
        let tail_start = size.saturating_sub(mpeg_ts::TAIL).max(mpeg_ts::HEAD);
        let tail = read_at(&mut file, tail_start, mpeg_ts::TAIL).map_err(cannot_open)?;
        return mpeg_ts::read(&head, &tail)
            .map(Some)
            .map_err(|error| invalid("MPEG-TS", &error));
    }
    let mut file = BoundedFile::new(file).map_err(cannot_open)?;
    if matroska {
        cut_short(matroska::declared_end(&mut file))?;
        return matroska::read(&mut file)
            .map(Some)
            .map_err(|error| invalid("Matroska", &error));
    }
    cut_short(mp4::declared_end(&mut file))?;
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

    const RECORDED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/recorded");

    #[tokio::test]
    async fn reads_a_tiny_matroska_file() {
        let path = Path::new(RECORDED).join("episode-21m14s-1280x720.mkv");
        let container = HeaderReader.read(&path).await.unwrap().unwrap();
        assert_eq!(
            container,
            Container {
                duration: Some(Duration::from_millis(1_274_496)),
                picture: Some(Picture {
                    width: 1280,
                    height: 720
                }),
                // #2409: its H.264 stream is 8 bits, which no HDR is.
                color: Some(bowerbird_core::plugin::Color {
                    dolby_vision: false,
                    hdr: None,
                }),
                ..Container::default()
            }
        );
    }

    const FFMPEG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/ffmpeg");

    /// The video track's picture size, from heads a real muxer wrote. The Matroska head is
    /// the start of a larger file, so it is parsed past the cut-short check.
    #[test]
    fn reads_the_picture_of_muxer_written_headers() {
        type Reader = fn(&mut BoundedFile<File>) -> Result<Container, String>;
        let cases: [(&str, Reader, u32, u32, Resolution); 2] = [
            (
                "hevc-3840x1608-head.mkv",
                matroska::read,
                3840,
                1608,
                Resolution::P2160,
            ),
            (
                "hevc-1920x1080-head.mp4",
                mp4::read,
                1920,
                1080,
                Resolution::P1080,
            ),
        ];
        for (file, read, width, height, resolution) in cases {
            let mut head =
                BoundedFile::new(File::open(Path::new(FFMPEG).join(file)).unwrap()).unwrap();
            let picture = read(&mut head).unwrap().picture.unwrap();
            assert_eq!(picture, Picture { width, height }, "{file}");
            assert_eq!(picture.resolution(), resolution, "{file}");
        }
    }

    /// #1036: a download that never finished says so, with how much of it is there.
    #[tokio::test]
    async fn says_a_file_is_empty_or_cut_short() {
        let dir = tempfile::tempdir().unwrap();
        let mkv = std::fs::read(Path::new(RECORDED).join("episode-21m14s-1280x720.mkv")).unwrap();
        // ftyp, then an mdat that claims 3000 bytes where 100 are.
        let mut mp4 = b"\0\0\0\x14ftypisom\0\0\x02\0isom".to_vec();
        mp4.extend(b"\0\0\x0b\xb8mdat");
        mp4.resize(100, 0);
        let avi = std::fs::read(Path::new(RECORDED).join("film-10m20s-576x432.avi")).unwrap();
        let cases = [
            ("third.mkv", &mkv[..mkv.len() / 3], Some(5562)),
            ("cut.mp4", &mp4[..], Some(3020)),
            ("cut.avi", &avi[..200], Some(10240)),
            ("empty.mkv", &[][..], None),
            ("empty.mp4", &[][..], None),
            ("empty.m2ts", &[][..], None),
        ];
        for (name, bytes, declared) in cases {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let failure = HeaderReader.read(&path).await.unwrap_err();
            let why = match declared {
                Some(_) => Unchecked::CutShort,
                None => Unchecked::Empty,
            };
            assert_eq!(failure.why, why, "{name}: {failure}");
            assert_eq!(failure.declared_bytes, declared, "{name}");
        }
        let path = dir.path().join("third.mkv");
        let failure = HeaderReader.read(&path).await.unwrap_err();
        assert_eq!(failure.to_string(), "1.85KB of 5.56KB");
        // A muxer-written head is cut short too; before its Segment it is unreadable.
        let head = std::fs::read(Path::new(FFMPEG).join("hevc-3840x1608-head.mkv")).unwrap();
        for (keep, why) in [
            (head.len(), Unchecked::CutShort),
            (20, Unchecked::Unreadable),
        ] {
            std::fs::write(&path, &head[..keep]).unwrap();
            let failure = HeaderReader.read(&path).await.unwrap_err();
            assert_eq!(failure.why, why, "{keep} bytes: {failure}");
        }
    }

    /// #1037: Blu-ray remuxes and TV captures in 188- and 192-byte packets.
    #[tokio::test]
    async fn reads_transport_streams_from_disk() {
        use crate::sequence_header::build as header;
        let dir = tempfile::tempdir().unwrap();
        let cases = [
            (
                "film.ts",
                0x1B,
                header::h264(1920, 1080),
                false,
                (1920, 1080),
            ),
            (
                "film.m2ts",
                0x1B,
                header::h264(1920, 1080),
                true,
                (1920, 1080),
            ),
            (
                "film.mts",
                0x24,
                header::hevc(3840, 2160),
                false,
                (3840, 2160),
            ),
            (
                "uhd.m2ts",
                0x24,
                header::hevc(3840, 2160),
                true,
                (3840, 2160),
            ),
        ];
        for (name, stream_type, sequence_header, m2ts, (width, height)) in cases {
            let stride = if m2ts { 192 } else { 188 };
            let packets = mpeg_ts::build::ts(6720, stream_type, &sequence_header, m2ts);
            // Past the head, so the last clock comes from the tail.
            let mut stream = packets[..stride * 6].to_vec();
            while stream.len() < (mpeg_ts::HEAD + mpeg_ts::TAIL * 2) as usize {
                stream.extend_from_slice(&packets[stride * 3..stride * 6]);
            }
            stream.extend_from_slice(&packets[stride * 6..]);
            let path = dir.path().join(name);
            std::fs::write(&path, &stream).unwrap();
            let container = HeaderReader.read(&path).await.unwrap().unwrap();
            assert_eq!(
                container.duration,
                Some(Duration::from_secs(6720)),
                "{name}"
            );
            assert_eq!(container.picture, Some(Picture { width, height }), "{name}");
        }
    }

    /// Each fixture under another container's name, and a file that is not there (#797).
    #[tokio::test]
    async fn says_why_a_file_was_not_read() {
        let dir = tempfile::tempdir().unwrap();
        let avi = std::fs::read(Path::new(RECORDED).join("film-10m20s-576x432.avi")).unwrap();
        let mkv = std::fs::read(Path::new(FFMPEG).join("hevc-3840x1608-head.mkv")).unwrap();
        let mp4 = std::fs::read(Path::new(FFMPEG).join("hevc-1920x1080-head.mp4")).unwrap();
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
        let path = Path::new(FFMPEG).join("tagged-1280x720-head.mkv");
        let container = HeaderReader.read(&path).await.unwrap().unwrap();
        assert_eq!(container.title.as_deref(), Some("Die Hard"));
        assert_eq!(container.year, Some(1988));
        assert_eq!(container.ids.imdb_id.as_deref(), Some("tt0095016"));
        assert_eq!(container.ids.tmdb_id, Some(562));
        assert_eq!(container.duration, Some(Duration::from_millis(2211)));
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
        for (name, bytes) in [("film.ts", &[0x47; 188][..]), ("film.m2ts", &[0; 192][..])] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            let error = HeaderReader.read(&path).await.unwrap_err();
            assert_eq!(error.why, Unchecked::Unreadable, "{name}: {error}");
        }
        let iso = dir.path().join("film.iso");
        std::fs::write(&iso, b"CD001").unwrap();
        assert_eq!(HeaderReader.read(&iso).await.unwrap(), None, "a disc image");
    }

    #[tokio::test]
    async fn reads_avi_from_disk() {
        let avi = Path::new(RECORDED).join("film-10m20s-576x432.avi");
        let container = HeaderReader.read(&avi).await.unwrap().unwrap();
        assert_eq!(container.duration.map(|d| d.as_secs()), Some(620));
    }

    /// #2250: the color a 4K file's headers give, in both containers, from a file on disk.
    #[tokio::test]
    async fn hdr10_hlg_dolby_vision_and_sdr_files_read_as_such_from_their_headers() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::testing::{self, Video};

        let color = |dolby_vision, hdr| Some(Color { dolby_vision, hdr });
        let cases = [
            (
                "a Blu-ray remux in HDR10",
                Some(16),
                None,
                color(false, Some(Hdr::Hdr10)),
            ),
            (
                "a broadcast capture in HLG",
                Some(18),
                None,
                color(false, Some(Hdr::Hlg)),
            ),
            (
                "a web episode in plain SDR",
                Some(1),
                None,
                color(false, None),
            ),
            (
                "a web episode in Dolby Vision over HDR10",
                Some(16),
                Some(1),
                color(true, Some(Hdr::Hdr10)),
            ),
            // Profile 5's picture says no transfer; only its record names it.
            (
                "a web episode in Dolby Vision alone",
                Some(2),
                Some(0),
                color(true, None),
            ),
            ("an older encode that writes no color", None, None, None),
            (
                "a muxer that leaves the transfer unspecified",
                Some(2),
                None,
                None,
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (scenario, transfer, dolby_vision, want) in cases {
            let video = Video {
                transfer,
                dolby_vision,
                ..Video::uhd()
            };
            for (extension, bytes) in [
                ("mkv", testing::matroska(video)),
                ("mp4", testing::mp4(video)),
            ] {
                let path = dir.path().join(format!("film.{extension}"));
                std::fs::write(&path, bytes).unwrap();
                let container = HeaderReader.read(&path).await.unwrap().unwrap();
                assert_eq!(container.color, want, "{scenario}, {extension}");
                assert_eq!(
                    container.picture.map(Picture::resolution),
                    Some(Resolution::P2160),
                    "{scenario}, {extension}"
                );
            }
        }
    }

    /// #2409: the color a file's headers give, read from `bytes` written to disk as `name`.
    async fn color_of(name: &str, bytes: &[u8]) -> Option<bowerbird_core::plugin::Color> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        HeaderReader.read(&path).await.unwrap().unwrap().color
    }

    fn hdr10() -> Option<bowerbird_core::plugin::Color> {
        Some(bowerbird_core::plugin::Color {
            dolby_vision: false,
            hdr: Some(bowerbird_core::Hdr::Hdr10),
        })
    }

    fn not_hdr() -> Option<bowerbird_core::plugin::Color> {
        Some(bowerbird_core::plugin::Color {
            dolby_vision: false,
            hdr: None,
        })
    }

    /// A 4K film whose container states no color and whose stream's header is `sps`.
    fn stream_only(sps: crate::sequence_header::build::Hevc) -> crate::testing::Video {
        crate::testing::Video {
            hevc: Some(sps),
            ..crate::testing::Video::uhd()
        }
    }

    #[tokio::test]
    async fn an_mkv_with_no_colour_element_and_a_pq_stream_reads_hdr10() {
        use crate::sequence_header::build::Hevc;
        let mkv = crate::testing::matroska(stream_only(Hevc::pq()));
        assert_eq!(color_of("film.mkv", &mkv).await, hdr10());
    }

    #[tokio::test]
    async fn an_mp4_with_no_colr_box_and_a_pq_stream_reads_hdr10() {
        use crate::sequence_header::build::Hevc;
        let mp4 = crate::testing::mp4(stream_only(Hevc::pq()));
        assert_eq!(color_of("film.mp4", &mp4).await, hdr10());
    }

    fn hevc_stream(sps: crate::sequence_header::build::Hevc) -> Vec<u8> {
        let mut stream = vec![0, 0, 0, 1];
        stream.extend(crate::sequence_header::build::hevc_nal(sps));
        stream
    }

    #[tokio::test]
    async fn an_mpeg_ts_with_a_pq_stream_reads_hdr10() {
        use crate::sequence_header::build::Hevc;
        for (name, m2ts) in [("film.ts", false), ("film.m2ts", true)] {
            let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(Hevc::pq()), m2ts);
            assert_eq!(color_of(name, &ts).await, hdr10(), "{name}");
        }
    }

    #[tokio::test]
    async fn an_mpeg_ts_with_the_dolby_vision_descriptor_reads_dolby_vision() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::sequence_header::build::Hevc;
        // Profile 8 with its base layer here, compatible with HDR10; profile 7's
        // enhancement-layer form, which names the base layer's pid first; profile 5, with no
        // compatible base. The stream states no transfer, so only the descriptor speaks.
        let single = [0xB0, 5, 1, 0, 8 << 1, (6 << 3) | 0b101, 1 << 4];
        let dual = [
            0xB0,
            7,
            1,
            0,
            7 << 1,
            (6 << 3) | 0b110,
            0xF0,
            0x11 << 3,
            6 << 4,
        ];
        let alone = [0xB0, 5, 1, 0, 5 << 1, (6 << 3) | 0b101, 0];
        let unspecified = Hevc {
            transfer: Some(2),
            ..Hevc::pq()
        };
        let cases: [(&[u8], Option<Hdr>); 3] = [
            (&single, Some(Hdr::Hdr10)),
            (&dual, Some(Hdr::Hdr10)),
            (&alone, None),
        ];
        for (descriptor, hdr) in cases {
            let stream = hevc_stream(unspecified);
            let ts = mpeg_ts::build::described(5400, 0x24, &stream, true, descriptor);
            assert_eq!(
                color_of("film.m2ts", &ts).await,
                Some(Color {
                    dolby_vision: true,
                    hdr
                }),
                "{descriptor:02x?}"
            );
        }
    }

    #[tokio::test]
    async fn a_stream_stating_bt709_reads_not_hdr() {
        use crate::sequence_header::build::{self, Hevc};
        let sps = Hevc {
            transfer: Some(1),
            ..Hevc::pq()
        };
        let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(sps), false);
        let mut h264 = vec![0, 0, 1];
        h264.extend(build::h264_nal(1920, 1080, Some(1)));
        let h264_ts = mpeg_ts::build::ts(5400, 0x1B, &h264, false);
        let cases = [
            ("film.mkv", crate::testing::matroska(stream_only(sps))),
            ("film.mp4", crate::testing::mp4(stream_only(sps))),
            ("film.ts", ts),
            ("capture.ts", h264_ts),
        ];
        for (name, bytes) in cases {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
    }

    #[tokio::test]
    async fn eight_bits_with_nothing_stated_reads_not_hdr() {
        use crate::sequence_header::build::Hevc;
        let sps = Hevc {
            bits: 8,
            transfer: None,
            ..Hevc::pq()
        };
        let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(sps), false);
        let h264 = crate::sequence_header::build::h264(1920, 1080);
        let h264_ts = mpeg_ts::build::ts(5400, 0x1B, &h264, false);
        let cases = [
            ("film.mkv", crate::testing::matroska(stream_only(sps))),
            ("film.mp4", crate::testing::mp4(stream_only(sps))),
            ("film.ts", ts),
            ("capture.ts", h264_ts),
        ];
        for (name, bytes) in cases {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
    }

    #[tokio::test]
    async fn ten_bits_with_nothing_stated_reads_not_known() {
        use crate::sequence_header::build::Hevc;
        let nothing = Hevc {
            transfer: None,
            ..Hevc::pq()
        };
        let unspecified = Hevc {
            transfer: Some(2),
            ..Hevc::pq()
        };
        for sps in [nothing, unspecified] {
            let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(sps), false);
            let cases = [
                ("film.mkv", crate::testing::matroska(stream_only(sps))),
                ("film.mp4", crate::testing::mp4(stream_only(sps))),
                ("film.ts", ts),
            ];
            for (name, bytes) in cases {
                assert_eq!(color_of(name, &bytes).await, None, "{name}, {sps:?}");
            }
        }
    }

    #[tokio::test]
    async fn a_container_fact_wins_over_the_streams() {
        use crate::sequence_header::build::Hevc;
        let pq_in_container = crate::testing::Video {
            transfer: Some(16),
            ..stream_only(Hevc {
                transfer: Some(1),
                ..Hevc::pq()
            })
        };
        let bt709_in_container = crate::testing::Video {
            transfer: Some(1),
            ..stream_only(Hevc::pq())
        };
        for (video, want) in [(pq_in_container, hdr10()), (bt709_in_container, not_hdr())] {
            for (name, bytes) in [
                ("film.mkv", crate::testing::matroska(video)),
                ("film.mp4", crate::testing::mp4(video)),
            ] {
                assert_eq!(color_of(name, &bytes).await, want, "{name}, {video:?}");
            }
        }
    }

    /// #2410: a 4K film whose stream's header is `sps` and whose first frame carries `frame`,
    /// in Matroska, MP4 and MPEG-TS.
    fn with_frame(
        container_transfer: Option<u16>,
        dolby_vision: Option<u8>,
        sps: crate::sequence_header::build::Hevc,
        frame: crate::first_frame::FrameColor,
    ) -> [(&'static str, Vec<u8>); 3] {
        let video = crate::testing::Video {
            transfer: container_transfer,
            dolby_vision,
            frame,
            ..stream_only(sps)
        };
        let mut stream = hevc_stream(sps);
        // The test transport stream's PES holds about 700 bytes.
        for nal in crate::testing::frame_units(frame, 40) {
            stream.extend([0, 0, 0, 1]);
            stream.extend(nal);
        }
        let ts = mpeg_ts::build::ts(5400, 0x24, &stream, false);
        [
            ("film.mkv", crate::testing::matroska(video)),
            ("film.mp4", crate::testing::mp4(video)),
            ("film.ts", ts),
        ]
    }

    #[tokio::test]
    async fn a_stream_stating_transfer_14_with_an_hlg_alternative_transfer_reads_hlg() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::first_frame::FrameColor;
        use crate::sequence_header::build::Hevc;
        let bt2020 = Hevc {
            transfer: Some(14),
            ..Hevc::pq()
        };
        let hlg = FrameColor {
            alternative_transfer: Some(18),
            ..FrameColor::default()
        };
        let want = Some(Color {
            dolby_vision: false,
            hdr: Some(Hdr::Hlg),
        });
        // The stream states 14; then the container does too, as some muxers copy it.
        for container in [None, Some(14)] {
            for (name, bytes) in with_frame(container, None, bt2020, hlg) {
                if container.is_some() && name == "film.ts" {
                    continue;
                }
                assert_eq!(color_of(name, &bytes).await, want, "{name}, {container:?}");
            }
        }
        // An alternative that is no HDR transfer leaves the stated one.
        let sdr = FrameColor {
            alternative_transfer: Some(1),
            ..FrameColor::default()
        };
        for (name, bytes) in with_frame(None, None, Hevc::pq(), sdr) {
            assert_eq!(color_of(name, &bytes).await, hdr10(), "{name}");
        }
    }

    #[tokio::test]
    async fn an_mp4_with_dolby_vision_only_in_its_first_frame_reads_dolby_vision() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::first_frame::FrameColor;
        use crate::sequence_header::build::Hevc;
        let rpu = FrameColor {
            dolby_vision: true,
            ..FrameColor::default()
        };
        // No `colr` box, no record, a stream that states no transfer: Dolby Vision alone.
        let unstated = Hevc {
            transfer: None,
            ..Hevc::pq()
        };
        // Over a PQ stream the base is HDR10.
        for (sps, hdr) in [(unstated, None), (Hevc::pq(), Some(Hdr::Hdr10))] {
            for (name, bytes) in with_frame(None, None, sps, rpu) {
                assert_eq!(
                    color_of(name, &bytes).await,
                    Some(Color {
                        dolby_vision: true,
                        hdr
                    }),
                    "{name}, {sps:?}"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_first_frame_with_hdr10_plus_metadata_reads_hdr10_plus() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::first_frame::FrameColor;
        use crate::sequence_header::build::Hevc;
        let plus = FrameColor {
            hdr10_plus: true,
            ..FrameColor::default()
        };
        let color = |dolby_vision, hdr| Some(Color { dolby_vision, hdr });
        for (name, bytes) in with_frame(None, None, Hevc::pq(), plus) {
            assert_eq!(
                color_of(name, &bytes).await,
                color(false, Some(Hdr::Hdr10Plus)),
                "{name}"
            );
        }
        // Under a Dolby Vision record over an HDR10 base, and with an RPU in the frame.
        let with_rpu = FrameColor {
            dolby_vision: true,
            ..plus
        };
        for (record, frame) in [(Some(1), plus), (None, with_rpu)] {
            for (name, bytes) in with_frame(Some(16), record, Hevc::pq(), frame) {
                if name == "film.ts" {
                    continue;
                }
                assert_eq!(
                    color_of(name, &bytes).await,
                    color(true, Some(Hdr::Hdr10Plus)),
                    "{name}, {record:?}"
                );
            }
        }
        // A stated transfer that is no PQ wins over the metadata.
        let bt709 = Hevc {
            transfer: Some(1),
            ..Hevc::pq()
        };
        for (name, bytes) in with_frame(None, None, bt709, plus) {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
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

    /// Every cut of a muxer-written head is refused; random damage ends in a value, never an abort.
    #[test]
    fn cut_or_damaged_headers_end_in_a_value() {
        type Reader = fn(&mut BoundedFile<std::io::Cursor<Vec<u8>>>) -> Result<Container, String>;
        let read = |reader: Reader, bytes: &[u8]| {
            let mut file = BoundedFile::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
            reader(&mut file)
        };
        let fixtures: [(&str, Reader); 4] = [
            ("ffmpeg/hevc-3840x1608-head.mkv", matroska::read),
            ("ffmpeg/hevc-1920x1080-head.mp4", mp4::read),
            ("ffmpeg/tagged-1280x720-head.mkv", matroska::read),
            ("recorded/episode-21m14s-1280x720.mkv", matroska::read),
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
                if file.starts_with("ffmpeg/") {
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
