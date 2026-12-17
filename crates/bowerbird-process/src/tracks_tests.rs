//! #2565: every track a file's headers state, read from made-up files on disk.

use bowerbird_core::plugin::{
    AudioCodec, AudioTrack, ContainerReader as _, SubtitleFormat, SubtitleTrack, TRACKS_KEPT,
    Tracks, VideoCodec, VideoTrack,
};

use crate::HeaderReader;
use crate::mpeg_ts::build::with_streams;
use crate::sequence_header::build::{Hevc, mpeg2};
use crate::testing::{self, Track, Video};

async fn tracks_of(name: &str, bytes: &[u8]) -> Tracks {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    HeaderReader.read(&path).await.unwrap().unwrap().tracks
}

fn language(code: &str) -> Option<String> {
    Some(code.to_owned())
}

fn audio(codec: AudioCodec, channels: Option<u8>, code: Option<&str>) -> AudioTrack {
    AudioTrack {
        codec: Some(codec),
        channels,
        language: code.and_then(language),
        ..AudioTrack::default()
    }
}

fn subtitle(format: SubtitleFormat, code: Option<&str>) -> SubtitleTrack {
    SubtitleTrack {
        format: Some(format),
        language: code.and_then(language),
        ..SubtitleTrack::default()
    }
}

/// Mutation: `audio_and_subtitles` reading `FlagForced` as `FlagDefault` fails the forced
/// subtitle; dropping the `LanguageBCP47`-less path's two-letter mapping reads `hun`.
#[tokio::test]
async fn a_matroska_file_reads_back_two_audio_and_two_subtitle_tracks() {
    let video = Video {
        hevc: Some(Hevc::pq()),
        ..Video::uhd()
    };
    let tracks = [
        Track {
            codec: "A_EAC3",
            language: Some("eng"),
            channels: Some(6),
            default: Some(true),
            name: Some("Surround 5.1"),
            ..Track::default()
        },
        Track {
            codec: "A_DTS/LOSSLESS",
            language: Some("hun"),
            channels: Some(8),
            default: Some(false),
            ..Track::default()
        },
        Track {
            subtitles: true,
            codec: "S_TEXT/UTF8",
            language: Some("eng"),
            default: Some(false),
            forced: Some(true),
            name: Some("Forced"),
            ..Track::default()
        },
        // German by its bibliographic code; no flags, so the schema's defaults.
        Track {
            subtitles: true,
            codec: "S_HDMV/PGS",
            language: Some("ger"),
            ..Track::default()
        },
    ];
    let file = testing::matroska_tracks(video, Some(41_708_333), &tracks);
    let read = tracks_of("film.mkv", &file).await;
    assert_eq!(
        read,
        Tracks {
            video: Some(VideoTrack {
                codec: Some(VideoCodec::Hevc),
                bit_depth: Some(10),
                frame_rate: Some(23_976),
            }),
            audio: vec![
                AudioTrack {
                    default: Some(true),
                    name: Some("Surround 5.1".to_owned()),
                    ..audio(AudioCodec::Eac3, Some(6), Some("en"))
                },
                AudioTrack {
                    default: Some(false),
                    ..audio(AudioCodec::DtsHdMa, Some(8), Some("hu"))
                },
            ],
            subtitles: vec![
                SubtitleTrack {
                    forced: Some(true),
                    default: Some(false),
                    name: Some("Forced".to_owned()),
                    ..subtitle(SubtitleFormat::Srt, Some("en"))
                },
                SubtitleTrack {
                    forced: Some(false),
                    default: Some(true),
                    ..subtitle(SubtitleFormat::Pgs, Some("de"))
                },
            ],
        }
    );
}

/// Mutation: `dec3` reading the JOC flag from the byte before the extension reads no Atmos;
/// the ASC channel configuration ignored reads the entry's 6.
#[tokio::test]
async fn an_mp4_file_reads_back_two_audio_and_two_subtitle_tracks() {
    // One independent substream: 3/2 with LFE, no dependents; then the JOC extension.
    let dec3 = testing::mp4_box(b"dec3", &[0, 0, 0x20, 0x0F, 0x00, 0x01, 0x10]);
    // ES descriptor, decoder configuration (AAC), AudioSpecificConfig: AAC LC, 48 kHz,
    // 2 channels.
    let esds = testing::mp4_box(
        b"esds",
        &[
            0, 0, 0, 0, 0x03, 22, 0, 1, 0, 0x04, 17, 0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
            0x05, 2, 0x11, 0x90,
        ],
    );
    let tracks = [
        Track {
            codec: "ec-3",
            config: dec3,
            language: Some("eng"),
            channels: Some(2),
            default: Some(true),
            name: Some("Atmos"),
            ..Track::default()
        },
        Track {
            codec: "mp4a",
            config: esds,
            language: Some("jpn"),
            channels: Some(6),
            default: Some(false),
            ..Track::default()
        },
        Track {
            subtitles: true,
            codec: "tx3g",
            language: Some("eng"),
            default: Some(false),
            forced: Some(true),
            ..Track::default()
        },
        Track {
            subtitles: true,
            codec: "wvtt",
            language: Some("fre"),
            default: Some(true),
            ..Track::default()
        },
    ];
    let file = testing::mp4_tracks(Video::uhd(), Some(1001), &tracks);
    let read = tracks_of("film.mp4", &file).await;
    assert_eq!(
        read,
        Tracks {
            video: Some(VideoTrack {
                codec: Some(VideoCodec::Hevc),
                bit_depth: None,
                frame_rate: Some(23_976),
            }),
            audio: vec![
                AudioTrack {
                    atmos: Some(true),
                    default: Some(true),
                    name: Some("Atmos".to_owned()),
                    ..audio(AudioCodec::Eac3, Some(6), Some("en"))
                },
                AudioTrack {
                    default: Some(false),
                    ..audio(AudioCodec::Aac, Some(2), Some("ja"))
                },
            ],
            subtitles: vec![
                SubtitleTrack {
                    forced: Some(true),
                    default: Some(false),
                    ..subtitle(SubtitleFormat::TimedText, Some("en"))
                },
                SubtitleTrack {
                    default: Some(true),
                    ..subtitle(SubtitleFormat::WebVtt, Some("fr"))
                },
            ],
        }
    );
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len()).unwrap().to_le_bytes();
    let mut chunk = [&id[..], &size, body].concat();
    if body.len() % 2 == 1 {
        chunk.push(0);
    }
    chunk
}

fn list(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    chunk(b"LIST", &[&kind[..], body].concat())
}

/// A stream header of `kind` at `rate` over `scale`, and its format and name chunks.
fn avi_stream(kind: &[u8; 4], format: &[u8], name: Option<&str>) -> Vec<u8> {
    let mut strh = vec![0; 56];
    strh[..4].copy_from_slice(kind);
    strh[20..24].copy_from_slice(&1u32.to_le_bytes());
    strh[24..28].copy_from_slice(&25u32.to_le_bytes());
    strh[32..36].copy_from_slice(&250u32.to_le_bytes());
    let mut body = chunk(b"strh", &strh);
    if !format.is_empty() {
        body.extend(chunk(b"strf", format));
    }
    if let Some(name) = name {
        body.extend(chunk(b"strn", format!("{name}\0").as_bytes()));
    }
    list(b"strl", &body)
}

fn wave(tag: u16, channels: u16) -> Vec<u8> {
    let mut format = vec![0; 18];
    format[..2].copy_from_slice(&tag.to_le_bytes());
    format[2..4].copy_from_slice(&channels.to_le_bytes());
    format
}

/// AVI states no language, default or forced flag, nor a subtitle stream's format.
///
/// Mutation: `other_stream` reading nChannels at 4 fails both channel counts.
#[tokio::test]
async fn an_avi_file_reads_back_two_audio_and_two_subtitle_tracks() {
    let mut avih = vec![0; 56];
    avih[0..4].copy_from_slice(&40_000u32.to_le_bytes());
    avih[16..20].copy_from_slice(&250u32.to_le_bytes());
    let mut bitmap = vec![0; 40];
    bitmap[4..8].copy_from_slice(&720u32.to_le_bytes());
    bitmap[8..12].copy_from_slice(&576u32.to_le_bytes());
    bitmap[16..20].copy_from_slice(b"XVID");
    let hdrl = [
        chunk(b"avih", &avih),
        avi_stream(b"vids", &bitmap, None),
        avi_stream(b"auds", &wave(0x2000, 6), Some("English 5.1")),
        avi_stream(b"auds", &wave(0x0055, 2), None),
        avi_stream(b"txts", &[], Some("English")),
        avi_stream(b"txts", &[], None),
    ]
    .concat();
    let body = [&b"AVI "[..], &list(b"hdrl", &hdrl), &list(b"movi", &[])].concat();
    let file = chunk(b"RIFF", &body);
    let read = tracks_of("film.avi", &file).await;
    assert_eq!(
        read,
        Tracks {
            video: Some(VideoTrack {
                codec: Some(VideoCodec::Mpeg4Part2),
                bit_depth: Some(8),
                frame_rate: Some(25_000),
            }),
            audio: vec![
                AudioTrack {
                    name: Some("English 5.1".to_owned()),
                    ..audio(AudioCodec::Ac3, Some(6), None)
                },
                audio(AudioCodec::Mp3, Some(2), None),
            ],
            subtitles: vec![
                SubtitleTrack {
                    name: Some("English".to_owned()),
                    ..SubtitleTrack::default()
                },
                SubtitleTrack::default(),
            ],
        }
    );
}

/// A transport stream states no channels, flags or names.
///
/// Mutation: `other_stream` taking a teletext page of type 1 (the index) as subtitles reads
/// the index's language.
#[tokio::test]
async fn a_transport_stream_reads_back_two_audio_and_two_subtitle_tracks() {
    let others: [(u8, &[u8]); 4] = [
        (0x81, &[0x0A, 4, b'e', b'n', b'g', 0]),
        (0x06, &[0x7A, 1, 0, 0x0A, 4, b'h', b'u', b'n', 0]),
        (0x06, &[0x59, 8, b'e', b'n', b'g', 0x10, 0, 1, 0, 1]),
        // An index page in English, then a subtitle page in German.
        (
            0x06,
            &[
                0x56,
                10,
                b'e',
                b'n',
                b'g',
                1 << 3,
                0,
                b'd',
                b'e',
                b'u',
                2 << 3,
                0x88,
            ],
        ),
    ];
    let stream = with_streams(60, (0x02, &mpeg2(720, 576), &[]), false, &others);
    let read = tracks_of("capture.ts", &stream).await;
    assert_eq!(
        read,
        Tracks {
            video: Some(VideoTrack {
                codec: Some(VideoCodec::Mpeg2),
                bit_depth: Some(8),
                frame_rate: Some(25_000),
            }),
            audio: vec![
                audio(AudioCodec::Ac3, None, Some("en")),
                audio(AudioCodec::Eac3, None, Some("hu")),
            ],
            subtitles: vec![
                subtitle(SubtitleFormat::Dvb, Some("en")),
                subtitle(SubtitleFormat::Teletext, Some("de")),
            ],
        }
    );
}

/// `und` in every container that states a language, and none at all in a transport stream.
///
/// Mutation: `language_tag` keeping `und` fails each.
#[tokio::test]
async fn a_track_whose_headers_state_no_language_reads_not_known() {
    let undetermined = |subtitles, codec| Track {
        subtitles,
        codec,
        language: Some("und"),
        ..Track::default()
    };
    let mkv = testing::matroska_tracks(
        Video::uhd(),
        None,
        &[
            undetermined(false, "A_AC3"),
            undetermined(true, "S_TEXT/ASS"),
        ],
    );
    let mp4 = testing::mp4_tracks(
        Video::uhd(),
        None,
        &[undetermined(false, "ac-3"), undetermined(true, "tx3g")],
    );
    let ts = with_streams(
        60,
        (0x02, &mpeg2(720, 576), &[]),
        false,
        &[
            (0x81, &[]),
            (0x06, &[0x59, 8, b'u', b'n', b'd', 0x10, 0, 1, 0, 1]),
        ],
    );
    for (name, bytes) in [("film.mkv", mkv), ("film.mp4", mp4), ("capture.ts", ts)] {
        let read = tracks_of(name, &bytes).await;
        let languages: Vec<_> = (read.audio.iter().map(|track| &track.language))
            .chain(read.subtitles.iter().map(|track| &track.language))
            .collect();
        assert_eq!(languages, [&None, &None], "{name}");
    }
}

/// Matroska's schema makes an absent `Language` English: mkvmerge leaves it out of an
/// English track.
///
/// Mutation: reading an absent `Language` as not known.
#[tokio::test]
async fn a_matroska_track_without_a_language_element_is_english() {
    let track = Track {
        codec: "A_AAC",
        ..Track::default()
    };
    let mkv = testing::matroska_tracks(Video::uhd(), None, &[track]);
    let read = tracks_of("film.mkv", &mkv).await;
    assert_eq!(read.audio[0].language.as_deref(), Some("en"));
    assert_eq!(read.audio[0].channels, Some(1), "the schema's default");
}

/// A header listing thousands of tracks keeps the first [`TRACKS_KEPT`] of each kind, and a
/// cut anywhere in the track headers ends in a value.
///
/// Mutation: `keep` with no cap keeps 1000 of each.
#[tokio::test]
async fn thousands_of_tracks_keep_64_and_cut_headers_end_in_a_value() {
    let many: Vec<Track> = (0..2000)
        .map(|n| Track {
            subtitles: n % 2 == 1,
            codec: if n % 2 == 1 { "S_TEXT/UTF8" } else { "A_OPUS" },
            name: Some("a track"),
            ..Track::default()
        })
        .collect();
    let mkv = testing::matroska_tracks(Video::uhd(), None, &many);
    let mp4 = testing::mp4_tracks(Video::uhd(), None, &many);
    for (name, bytes) in [("film.mkv", &mkv), ("film.mp4", &mp4)] {
        let read = tracks_of(name, bytes).await;
        assert_eq!(read.audio.len(), TRACKS_KEPT, "{name}");
        assert_eq!(read.subtitles.len(), TRACKS_KEPT, "{name}");
    }
    let dir = tempfile::tempdir().unwrap();
    let few = &many[..4];
    let files = [
        (
            "film.mkv",
            testing::matroska_tracks(Video::uhd(), Some(1), few),
        ),
        ("film.mp4", testing::mp4_tracks(Video::uhd(), Some(1), few)),
    ];
    for (name, whole) in files {
        let path = dir.path().join(name);
        for end in (0..whole.len()).step_by(3) {
            std::fs::write(&path, &whole[..end]).unwrap();
            let _ = HeaderReader.read(&path).await;
        }
    }
}
