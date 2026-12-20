use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::Path;
use std::time::Instant;

#[cfg(test)]
use bowerbird_core::plugin::Picture;
use bowerbird_core::plugin::{Container, ContainerReader, ReadFailure, unchecked};
use futures::FutureExt as _;
use futures::future::BoxFuture;

use crate::process::bounded_file::BoundedFile;
use crate::process::{avi, matroska, mp4, mpeg_ts};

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
    // A cut-short file keeps the color its headers state: they are written first.
    let cut_short_or =
        |format: &str, declared: Option<u64>, read: Result<Container, String>| match declared {
            Some(declared) if declared > size => Err(ReadFailure::cut_short(
                size,
                declared,
                read.ok().and_then(|container| container.color),
            )),
            _ => read
                .map(|mut container| {
                    crate::process::tracks::kinds_from_names(&mut container.tracks);
                    Some(container)
                })
                .map_err(|error| {
                    ReadFailure::unreadable(format!("not a readable {format} file: {error}"))
                }),
        };
    if avi {
        let head = read_at(&mut file, 0, avi::HEAD).map_err(cannot_open)?;
        return cut_short_or("AVI", avi::declared_end(&head), avi::read(&head));
    }
    if mpeg_ts {
        let head = read_at(&mut file, 0, mpeg_ts::HEAD).map_err(cannot_open)?;
        // Empty when the head holds the whole file.
        let tail_start = size.saturating_sub(mpeg_ts::TAIL).max(mpeg_ts::HEAD);
        let tail = read_at(&mut file, tail_start, mpeg_ts::TAIL).map_err(cannot_open)?;
        // A sample that fails to read is skipped: the reading only gets coarser.
        let sample = |offset| read_at(&mut file, offset, mpeg_ts::SAMPLE_LEN).ok();
        let read = mpeg_ts::read(&head, &tail, size, sample);
        return cut_short_or("MPEG-TS", None, read);
    }
    let mut file = BoundedFile::new(file).map_err(cannot_open)?;
    if matroska {
        let declared = matroska::declared_end(&mut file);
        return cut_short_or("Matroska", declared, matroska::read(&mut file));
    }
    let declared = mp4::declared_end(&mut file);
    cut_short_or("MP4", declared, mp4::read(&mut file))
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

    use bowerbird_core::plugin::{AudioTrack, Tracks, Unchecked, VideoTrack};
    use bowerbird_core::{Audio, Codec, Resolution};

    use super::*;

    const RECORDED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/process/recorded"
    );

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
                    silent: false,
                }),
                // #2565: its one audio track states `und`.
                tracks: Tracks {
                    video: Some(VideoTrack {
                        codec: Some(Codec::H264),
                        bit_depth: Some(8),
                        frame_rate: Some(23_976),
                    }),
                    audio: vec![AudioTrack {
                        codec: Some(Audio::Ac3),
                        channels: Some(6),
                        default: Some(true),
                        ..AudioTrack::default()
                    }],
                    subtitles: Vec::new(),
                },
                ..Container::default()
            }
        );
    }

    const FFMPEG: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/process/ffmpeg");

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
        use crate::process::sequence_header::build as header;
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

        use crate::process::testing::{self, Video};

        let color = |dolby_vision, hdr| {
            Some(Color {
                dolby_vision,
                hdr,
                silent: false,
            })
        };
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
            silent: false,
        })
    }

    fn not_hdr() -> Option<bowerbird_core::plugin::Color> {
        Some(bowerbird_core::plugin::Color {
            dolby_vision: false,
            hdr: None,
            silent: false,
        })
    }

    /// A 4K film whose container states no color and whose stream's header is `sps`.
    fn stream_only(
        sps: crate::process::sequence_header::build::Hevc,
    ) -> crate::process::testing::Video {
        crate::process::testing::Video {
            hevc: Some(sps),
            ..crate::process::testing::Video::uhd()
        }
    }

    #[tokio::test]
    async fn an_mkv_with_no_colour_element_and_a_pq_stream_reads_hdr10() {
        use crate::process::sequence_header::build::Hevc;
        let mkv = crate::process::testing::matroska(stream_only(Hevc::pq()));
        assert_eq!(color_of("film.mkv", &mkv).await, hdr10());
    }

    #[tokio::test]
    async fn an_mp4_with_no_colr_box_and_a_pq_stream_reads_hdr10() {
        use crate::process::sequence_header::build::Hevc;
        let mp4 = crate::process::testing::mp4(stream_only(Hevc::pq()));
        assert_eq!(color_of("film.mp4", &mp4).await, hdr10());
    }

    fn hevc_stream(sps: crate::process::sequence_header::build::Hevc) -> Vec<u8> {
        let mut stream = vec![0, 0, 0, 1];
        stream.extend(crate::process::sequence_header::build::hevc_nal(sps));
        stream
    }

    #[tokio::test]
    async fn an_mpeg_ts_with_a_pq_stream_reads_hdr10() {
        use crate::process::sequence_header::build::Hevc;
        for (name, m2ts) in [("film.ts", false), ("film.m2ts", true)] {
            let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(Hevc::pq()), m2ts);
            assert_eq!(color_of(name, &ts).await, hdr10(), "{name}");
        }
    }

    #[tokio::test]
    async fn an_mpeg_ts_with_the_dolby_vision_descriptor_reads_dolby_vision() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::process::sequence_header::build::Hevc;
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
                    hdr,
                    silent: false,
                }),
                "{descriptor:02x?}"
            );
        }
    }

    #[tokio::test]
    async fn a_stream_stating_bt709_reads_not_hdr() {
        use crate::process::sequence_header::build::{self, Hevc};
        let sps = Hevc {
            transfer: Some(1),
            ..Hevc::pq()
        };
        let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(sps), false);
        let mut h264 = vec![0, 0, 1];
        h264.extend(build::h264_nal(1920, 1080, Some(1)));
        let h264_ts = mpeg_ts::build::ts(5400, 0x1B, &h264, false);
        let cases = [
            (
                "film.mkv",
                crate::process::testing::matroska(stream_only(sps)),
            ),
            ("film.mp4", crate::process::testing::mp4(stream_only(sps))),
            ("film.ts", ts),
            ("capture.ts", h264_ts),
        ];
        for (name, bytes) in cases {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
    }

    #[tokio::test]
    async fn eight_bits_with_nothing_stated_reads_not_hdr() {
        use crate::process::sequence_header::build::Hevc;
        let sps = Hevc {
            bits: 8,
            transfer: None,
            ..Hevc::pq()
        };
        let ts = mpeg_ts::build::ts(5400, 0x24, &hevc_stream(sps), false);
        let h264 = crate::process::sequence_header::build::h264(1920, 1080);
        let h264_ts = mpeg_ts::build::ts(5400, 0x1B, &h264, false);
        let cases = [
            (
                "film.mkv",
                crate::process::testing::matroska(stream_only(sps)),
            ),
            ("film.mp4", crate::process::testing::mp4(stream_only(sps))),
            ("film.ts", ts),
            ("capture.ts", h264_ts),
        ];
        for (name, bytes) in cases {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
    }

    /// #2625: a 10-bit stream whose container, sequence header and first frame state no
    /// transfer (or an unspecified one), no record, no RPU and no HDR10+ is not HDR. The
    /// same MP4 with its first sample not found stays not known.
    ///
    /// Mutation: `color` without the silence rule: every read case reads not known. The
    /// rule not asking for the frame: the MP4 without its sample table reads not HDR.
    #[tokio::test]
    async fn ten_bits_with_nothing_stated_in_a_read_first_frame_reads_not_hdr() {
        use crate::process::sequence_header::build::Hevc;
        use crate::process::testing::{mp4_box, mp4_track};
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
                (
                    "film.mkv",
                    crate::process::testing::matroska(stream_only(sps)),
                ),
                ("film.mp4", crate::process::testing::mp4(stream_only(sps))),
                ("film.ts", ts),
            ];
            let silent = Some(bowerbird_core::plugin::Color {
                silent: true,
                ..not_hdr().unwrap()
            });
            for (name, bytes) in cases {
                assert_eq!(color_of(name, &bytes).await, silent, "{name}, {sps:?}");
            }
            let hvcc = mp4_box(b"hvcC", &crate::process::sequence_header::build::hvcc(sps));
            let mut no_sample = mp4_track(b"hvc1", &hvcc, &[0; 40]);
            let at = no_sample.windows(4).position(|w| w == b"stco").unwrap();
            no_sample[at..at + 4].copy_from_slice(b"skip");
            assert_eq!(color_of("film.mp4", &no_sample).await, None, "{sps:?}");
        }
    }

    #[tokio::test]
    async fn a_container_fact_wins_over_the_streams() {
        use crate::process::sequence_header::build::Hevc;
        let pq_in_container = crate::process::testing::Video {
            transfer: Some(16),
            ..stream_only(Hevc {
                transfer: Some(1),
                ..Hevc::pq()
            })
        };
        let bt709_in_container = crate::process::testing::Video {
            transfer: Some(1),
            ..stream_only(Hevc::pq())
        };
        for (video, want) in [(pq_in_container, hdr10()), (bt709_in_container, not_hdr())] {
            for (name, bytes) in [
                ("film.mkv", crate::process::testing::matroska(video)),
                ("film.mp4", crate::process::testing::mp4(video)),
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
        sps: crate::process::sequence_header::build::Hevc,
        frame: crate::process::first_frame::FrameColor,
    ) -> [(&'static str, Vec<u8>); 3] {
        let video = crate::process::testing::Video {
            transfer: container_transfer,
            dolby_vision,
            frame,
            ..stream_only(sps)
        };
        let mut stream = hevc_stream(sps);
        // The test transport stream's PES holds about 700 bytes.
        for nal in crate::process::testing::frame_units(frame, 40) {
            stream.extend([0, 0, 0, 1]);
            stream.extend(nal);
        }
        let ts = mpeg_ts::build::ts(5400, 0x24, &stream, false);
        [
            ("film.mkv", crate::process::testing::matroska(video)),
            ("film.mp4", crate::process::testing::mp4(video)),
            ("film.ts", ts),
        ]
    }

    #[tokio::test]
    async fn a_stream_stating_transfer_14_with_an_hlg_alternative_transfer_reads_hlg() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::process::first_frame::FrameColor;
        use crate::process::sequence_header::build::Hevc;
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
            silent: false,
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

        use crate::process::first_frame::FrameColor;
        use crate::process::sequence_header::build::Hevc;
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
                        hdr,
                        silent: false,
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

        use crate::process::first_frame::FrameColor;
        use crate::process::sequence_header::build::Hevc;
        let plus = FrameColor {
            hdr10_plus: true,
            ..FrameColor::default()
        };
        let color = |dolby_vision, hdr| {
            Some(Color {
                dolby_vision,
                hdr,
                silent: false,
            })
        };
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

    /// Units each after a 4-byte length, as the measured records state.
    fn lengths(units: &[Vec<u8>]) -> Vec<u8> {
        units
            .iter()
            .flat_map(|unit| [&(unit.len() as u32).to_be_bytes()[..], unit].concat())
            .collect()
    }

    fn hlg() -> Option<bowerbird_core::plugin::Color> {
        Some(bowerbird_core::plugin::Color {
            dolby_vision: false,
            hdr: Some(bowerbird_core::Hdr::Hlg),
            silent: false,
        })
    }

    /// #2494: a 1080p HEVC Main 10 stream whose 23-byte record holds no parameter sets: its
    /// first frame's SPS states `transfer`. In Matroska as measured, and in MP4 (`hev1`).
    fn sets_in_the_frame(transfer: u8) -> [(&'static str, Vec<u8>); 2] {
        use crate::process::sequence_header::build::{self, Hevc};
        use crate::process::testing::{matroska_track, mp4_box, mp4_track};
        let sps = Hevc {
            width: 1920,
            height: 1080,
            transfer: Some(transfer),
            ..Hevc::pq()
        };
        let frame = lengths(&build::hevc_frame_with_sets(sps));
        let record = build::hvcc_without_arrays();
        [
            (
                "film.mkv",
                matroska_track("V_MPEGH/ISO/HEVC", &record, &frame),
            ),
            (
                "film.mp4",
                mp4_track(b"hev1", &mp4_box(b"hvcC", &record), &frame),
            ),
        ]
    }

    /// Mutation: the frame's SPS walked over as before: reads not known.
    #[tokio::test]
    async fn an_hevc_record_with_no_parameter_sets_and_a_pq_first_frame_reads_hdr10() {
        for (name, bytes) in sets_in_the_frame(16) {
            assert_eq!(color_of(name, &bytes).await, hdr10(), "{name}");
        }
    }

    /// Mutation: the SPS's transfer ignored (only its bits kept): reads not known.
    #[tokio::test]
    async fn an_hevc_record_with_no_parameter_sets_and_a_bt709_first_frame_reads_not_hdr() {
        for (name, bytes) in sets_in_the_frame(1) {
            assert_eq!(color_of(name, &bytes).await, not_hdr(), "{name}");
        }
    }

    /// #2494: H.264 stating BT.709, from its record or, with a 7-byte record of no sets, from
    /// its first frame; in Matroska and MP4.
    ///
    /// Mutation: H.264's SPS type read as 8: the frame cases read not known.
    #[tokio::test]
    async fn an_h264_stream_stating_bt709_reads_not_hdr_from_its_record_or_first_frame() {
        use crate::process::sequence_header::build;
        use crate::process::testing::{matroska_track, mp4_box, mp4_track};
        let sps = build::h264_nal(1920, 1080, Some(1));
        let in_frame = lengths(&build::h264_frame_with_sets(sps, None));
        let in_record = lengths(&build::h264_frame_with_sets(vec![0x09, 0xF0], None));
        let cases = [
            (build::avcc(1920, 1080, Some(1)), in_record),
            (build::avcc_without_sets(), in_frame),
        ];
        for (record, frame) in cases {
            let mkv = matroska_track("V_MPEG4/ISO/AVC", &record, &frame);
            let mp4 = mp4_track(b"avc1", &mp4_box(b"avcC", &record), &frame);
            for (name, bytes) in [("film.mkv", mkv), ("film.mp4", mp4)] {
                assert_eq!(
                    color_of(name, &bytes).await,
                    not_hdr(),
                    "{name}, {record:02x?}"
                );
            }
        }
    }

    /// #2494: a codec that carries 8 bits proves no HDR by its name alone: MPEG-2, MPEG-4 part
    /// 2 and VC-1, by Matroska codec id, FourCC or MP4 entry; VP9 by its frame's profile 0;
    /// H.264 by its SPS's 8 bits. VP9 profile 2 and an H.264 FourCC prove nothing.
    ///
    /// Mutation: `EIGHT_BITS` stating no bits: the cases but H.264 read not known.
    #[tokio::test]
    async fn a_codec_or_stated_bit_depth_of_8_bits_reads_not_hdr() {
        use crate::process::sequence_header::build;
        use crate::process::testing::{matroska_track, mp4_box, mp4_track};
        // A BITMAPINFOHEADER of 1920x1080 with its FourCC at 16.
        let vfw = |fourcc: &[u8; 4]| {
            let mut header = vec![0; 40];
            header[0] = 40;
            header[4..8].copy_from_slice(&1920u32.to_le_bytes());
            header[8..12].copy_from_slice(&1080u32.to_le_bytes());
            header[16..20].copy_from_slice(fourcc);
            header
        };
        let mut vp9 = vec![0x82, 0x49, 0x83, 0x42, 0x00];
        vp9.resize(300, 0x5A);
        let mut vp9_profile_2 = vp9.clone();
        vp9_profile_2[0] = 0x92;
        let slice = [0x5A; 200];
        let h264_frame = lengths(&build::h264_frame_with_sets(
            build::h264_nal(1920, 1080, None),
            None,
        ));
        let cases: [(&str, Vec<u8>, Option<bowerbird_core::plugin::Color>); 9] = [
            (
                "mpeg2.mkv",
                matroska_track("V_MPEG2", &build::mpeg2(1920, 1080)[..], &slice),
                not_hdr(),
            ),
            (
                "asp.mkv",
                matroska_track("V_MPEG4/ISO/ASP", &[], &slice),
                not_hdr(),
            ),
            (
                "xvid.mkv",
                matroska_track("V_MS/VFW/FOURCC", &vfw(b"XVID"), &slice),
                not_hdr(),
            ),
            (
                "vc1.mkv",
                matroska_track("V_MS/VFW/FOURCC", &vfw(b"WVC1"), &slice),
                not_hdr(),
            ),
            (
                "mpeg4.mp4",
                mp4_track(b"mp4v", &mp4_box(b"esds", &[0; 20]), &slice),
                not_hdr(),
            ),
            ("vp9.mkv", matroska_track("V_VP9", &[], &vp9), not_hdr()),
            (
                "h264.mkv",
                matroska_track("V_MPEG4/ISO/AVC", &build::avcc_without_sets(), &h264_frame),
                not_hdr(),
            ),
            (
                "vp9-profile-2.mkv",
                matroska_track("V_VP9", &[], &vp9_profile_2),
                None,
            ),
            (
                "h264-vfw.mkv",
                matroska_track("V_MS/VFW/FOURCC", &vfw(b"H264"), &slice),
                None,
            ),
        ];
        for (name, bytes, want) in cases {
            assert_eq!(color_of(name, &bytes).await, want, "{name}");
        }
    }

    /// #2494: a download that stopped part way still states its Dolby Vision record (no
    /// compatible base, as profile 5 writes) and the color its headers give.
    ///
    /// Mutation: the cut-short failure built without the read's color: reads none.
    #[tokio::test]
    async fn a_cut_short_mkv_keeps_the_dolby_vision_its_record_states() {
        use bowerbird_core::plugin::Color;

        use crate::process::testing::{self, Video};
        let video = Video {
            dolby_vision: Some(0),
            ..Video::uhd()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        std::fs::write(&path, testing::cut_short_matroska(testing::matroska(video))).unwrap();
        let failure = HeaderReader.read(&path).await.unwrap_err();
        assert_eq!(failure.why, Unchecked::CutShort, "{failure}");
        assert_eq!(
            failure.color,
            Some(Color {
                dolby_vision: true,
                hdr: None,
                silent: false,
            })
        );
    }

    /// #2415: an AV1 stream's first frame: its HDR10+ metadata OBU, and a sequence header
    /// carried only there. In Matroska and MP4.
    ///
    /// Mutation: the metadata OBU's type read as 4: the HDR10+ case reads hdr10. The frame's
    /// sequence header skipped: the BT.709 case reads not known.
    #[tokio::test]
    async fn an_av1_first_frame_states_hdr10_plus_and_its_own_sequence_header() {
        use bowerbird_core::Hdr;
        use bowerbird_core::plugin::Color;

        use crate::process::sequence_header::build;
        use crate::process::testing::{matroska_track, mp4_box, mp4_track};
        // A record of 10 bits that carries no sequence header.
        let bare = vec![0x81, 12, 0x4C, 0];
        let plus = [
            build::av1_obu(2, &[]),
            build::av1_hdr10_plus(),
            build::av1_frame(100),
        ]
        .concat();
        let bt709 = [
            build::av1_obu(2, &[]),
            build::av1_sequence_header(10, Some(1)),
            build::av1_frame(100),
        ]
        .concat();
        let cases = [
            (
                build::av1c(10, Some(16)),
                plus,
                Some(Color {
                    dolby_vision: false,
                    hdr: Some(Hdr::Hdr10Plus),
                    silent: false,
                }),
            ),
            (bare.clone(), bt709, not_hdr()),
            (bare, build::av1_frame(100), None),
        ];
        for (record, frame, want) in cases {
            let mkv = matroska_track("V_AV1", &record, &frame);
            let mp4 = mp4_track(b"av01", &mp4_box(b"av1C", &record), &frame);
            for (name, bytes) in [("film.mkv", mkv), ("film.mp4", mp4)] {
                assert_eq!(color_of(name, &bytes).await, want, "{name}, {frame:02x?}");
            }
        }
    }

    /// #2415: an H.264 stream's first frame: its alternative transfer of HLG over a stated
    /// BT.2020, in Matroska, MP4 and MPEG-TS.
    ///
    /// Mutation: H.264's SEI type read as 5: every case reads not HDR.
    #[tokio::test]
    async fn an_h264_first_frame_with_an_hlg_alternative_transfer_reads_hlg() {
        use crate::process::sequence_header::build;
        use crate::process::testing::{matroska_track, mp4_box, mp4_track};
        let sps = build::h264_nal(1920, 1080, Some(14));
        let units = build::h264_frame_with_sets(sps, Some(build::h264_sei(&[(147, &[18])])));
        let frame = lengths(&units);
        let record = build::avcc_without_sets();
        let mut annex_b = Vec::new();
        for unit in &units {
            annex_b.extend([0, 0, 0, 1]);
            annex_b.extend(unit);
        }
        let cases = [
            (
                "film.mkv",
                matroska_track("V_MPEG4/ISO/AVC", &record, &frame),
            ),
            (
                "film.mp4",
                mp4_track(b"avc1", &mp4_box(b"avcC", &record), &frame),
            ),
            ("film.ts", mpeg_ts::build::ts(5400, 0x1B, &annex_b, false)),
        ];
        for (name, bytes) in cases {
            assert_eq!(color_of(name, &bytes).await, hlg(), "{name}");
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

    /// Every cut of a muxer-written head is refused, or reads its picture where only Tags past
    /// the cut are lost (#2494); random damage ends in a value, never an abort.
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
        let fixtures_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/process");
        for (file, reader) in fixtures {
            let whole = std::fs::read(fixtures_dir.join(file)).unwrap();
            let picture = read(reader, &whole).unwrap().picture;
            for end in 0..whole.len() {
                let cut = read(reader, &whole[..end]);
                if file.starts_with("ffmpeg/") {
                    let cut = cut.map(|container| container.picture);
                    assert!(cut.is_err() || cut == Ok(picture), "{file} cut at {end}");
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
