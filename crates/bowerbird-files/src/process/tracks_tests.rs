//! #2565: every track a file's headers state, read from made-up files on disk.

use bowerbird_core::plugin::{
    AudioTrack, ContainerReader as _, SubtitleFormat, SubtitleTrack, TRACKS_KEPT, Tracks,
    VideoTrack,
};
use bowerbird_core::{Audio, Codec};

use crate::process::HeaderReader;
use crate::process::audio_frame::build as frame;
use crate::process::mpeg_ts::build::{with_payloads, with_streams};
use crate::process::sequence_header::build::{Hevc, hevc_nal, mpeg2};
use crate::process::testing::{self, Track, Video};

async fn tracks_of(name: &str, bytes: &[u8]) -> Tracks {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    HeaderReader.read(&path).await.unwrap().unwrap().tracks
}

fn language(code: &str) -> Option<String> {
    Some(code.to_owned())
}

fn audio(codec: Audio, channels: Option<u8>, code: Option<&str>) -> AudioTrack {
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
                codec: Some(Codec::H265),
                bit_depth: Some(10),
                frame_rate: Some(23_976),
            }),
            audio: vec![
                AudioTrack {
                    default: Some(true),
                    name: Some("Surround 5.1".to_owned()),
                    ..audio(Audio::Eac3, Some(6), Some("en"))
                },
                AudioTrack {
                    default: Some(false),
                    ..audio(Audio::DtsHdMa, Some(8), Some("hu"))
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
                codec: Some(Codec::H265),
                bit_depth: None,
                frame_rate: Some(23_976),
            }),
            audio: vec![
                AudioTrack {
                    atmos: Some(true),
                    default: Some(true),
                    name: Some("Atmos".to_owned()),
                    ..audio(Audio::Eac3, Some(6), Some("en"))
                },
                AudioTrack {
                    default: Some(false),
                    ..audio(Audio::Aac, Some(2), Some("ja"))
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
                codec: Some(Codec::Xvid),
                bit_depth: Some(8),
                frame_rate: Some(25_000),
            }),
            audio: vec![
                AudioTrack {
                    name: Some("English 5.1".to_owned()),
                    ..audio(Audio::Ac3, Some(6), None)
                },
                audio(Audio::Mp3, Some(2), None),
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

/// A transport stream states no flags or names; with no audio frames in its head, no
/// channels either.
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
                codec: Some(Codec::Mpeg2),
                bit_depth: Some(8),
                frame_rate: Some(25_000),
            }),
            audio: vec![
                audio(Audio::Ac3, None, Some("en")),
                audio(Audio::Eac3, None, Some("hu")),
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

/// A 4K HEVC video track of 10 bits, as a remux carries.
fn remux() -> Video {
    Video {
        hevc: Some(Hevc::pq()),
        ..Video::uhd()
    }
}

/// #2625: a Blu-ray M2TS: each audio track's channels from its first frame (AC-3, the
/// Blu-ray E-AC-3 of an AC-3 core and a dependent substream, TrueHD with Atmos, DTS:X,
/// LPCM), a language only where the program map states one, the video's frame rate from
/// its sequence header's timing, and the PGS subtitle stream.
///
/// Mutation: the audio streams' first frames not read: no channels and no Atmos. The X
/// sync word not looked for: DTS:X reads DTS-HD MA.
#[tokio::test]
async fn a_blu_ray_transport_stream_reads_channels_from_each_audio_tracks_first_frame() {
    let english = [0x0A, 4, b'e', b'n', b'g', 0];
    let seven_one = 0b100_1111;
    let eac3 = [
        frame::ac3(7, true),
        frame::eac3(2, false, Some(1 << (15 - 6)), false),
    ]
    .concat();
    let dts_x = frame::dts(9, Some((8, &[&frame::xll(true)])));
    // LPCM's header: its size, then 3/2 with LFE at 48 kHz, 24 bits.
    let lpcm = [0x02, 0x40, (9 << 4) | 1, 0xC0, 0, 0];
    let others: [(u8, &[u8], &[u8]); 6] = [
        (0x81, &english, &frame::ac3(7, true)),
        (0x84, &[], &eac3),
        (0x83, &english, &frame::truehd(seven_one, true)),
        (0x86, &[], &dts_x),
        (0x80, &[], &lpcm),
        (0x90, &english, &[]),
    ];
    let mut sps = vec![0, 0, 0, 1];
    sps.extend(hevc_nal(Hevc {
        timing: Some((1001, 24_000)),
        ..Hevc::pq()
    }));
    let ts = with_payloads(5400, (0x24, &sps, &[]), true, &others);
    let read = tracks_of("film.m2ts", &ts).await;
    assert_eq!(
        read,
        Tracks {
            video: Some(VideoTrack {
                codec: Some(Codec::H265),
                bit_depth: Some(10),
                frame_rate: Some(23_976),
            }),
            audio: vec![
                audio(Audio::Ac3, Some(6), Some("en")),
                // #2630: the dependent substream's JOC flag states no Atmos.
                AudioTrack {
                    atmos: Some(false),
                    ..audio(Audio::Eac3, Some(8), None)
                },
                AudioTrack {
                    atmos: Some(true),
                    ..audio(Audio::TrueHd, Some(8), Some("en"))
                },
                audio(Audio::DtsX, Some(8), None),
                audio(Audio::Pcm, Some(6), None),
            ],
            subtitles: vec![subtitle(SubtitleFormat::Pgs, Some("en"))],
        }
    );
}

/// #2625: an H.264 transport stream's frame rate from its VUI, whose tick is a field's.
///
/// Mutation: H.264's ticks not doubled: reads 47952.
#[tokio::test]
async fn an_h264_transport_stream_reads_its_frame_rate_from_its_sequence_header() {
    use crate::process::sequence_header::build::h264_nal_timed;
    let mut sps = vec![0, 0, 0, 1];
    sps.extend(h264_nal_timed(1920, 1080, None, Some((1001, 24_000))));
    let ts = with_streams(5400, (0x1B, &sps, &[]), false, &[]);
    let read = tracks_of("capture.ts", &ts).await;
    assert_eq!(read.video.and_then(|video| video.frame_rate), Some(23_976));
}

/// #2625: in Matroska, whose `A_DTS` names every kind, a DTS track's first frame tells DTS,
/// DTS-HD MA, DTS-HD HRA and DTS:X apart and states the extension's channels.
///
/// Mutation: `dts` ignoring the extension substream: every track reads DTS with 6.
#[tokio::test]
async fn a_matroska_dts_track_reads_its_kind_from_its_first_frame() {
    let (xll, x, xbr) = (frame::xll(false), frame::xll(true), frame::xbr());
    let dts = |frame| Track {
        codec: "A_DTS",
        channels: Some(6),
        frame,
        ..Track::default()
    };
    let tracks = [
        dts(frame::dts(9, None)),
        dts(frame::dts(9, Some((8, &[&xll])))),
        dts(frame::dts(9, Some((6, &[&xbr])))),
        dts(frame::dts(9, Some((8, &[&x])))),
    ];
    let mkv = testing::matroska_tracks(remux(), None, &tracks);
    let read = tracks_of("film.mkv", &mkv).await;
    let kinds: Vec<_> = (read.audio.iter())
        .map(|track| (track.codec, track.channels))
        .collect();
    assert_eq!(
        kinds,
        [
            (Some(Audio::Dts), Some(6)),
            (Some(Audio::DtsHdMa), Some(8)),
            (Some(Audio::DtsHdHra), Some(6)),
            (Some(Audio::DtsX), Some(8)),
        ]
    );
}

/// #2625: a Matroska TrueHD track reads Atmos from its major sync, and an E-AC-3 track from
/// its JOC flag, as MP4 states it in `dec3`.
///
/// Mutation: `truehd` reading Atmos from `substream_info`'s low bit: reads false.
#[tokio::test]
async fn a_matroska_truehd_and_eac3_track_read_atmos_from_their_first_frame() {
    let tracks = [
        Track {
            codec: "A_TRUEHD",
            channels: Some(8),
            frame: frame::truehd(0b100_1111, true),
            ..Track::default()
        },
        Track {
            codec: "A_TRUEHD",
            frame: frame::truehd(0, false),
            ..Track::default()
        },
        Track {
            codec: "A_EAC3",
            channels: Some(6),
            frame: frame::eac3(7, true, None, true),
            ..Track::default()
        },
    ];
    let mkv = testing::matroska_tracks(remux(), None, &tracks);
    let read = tracks_of("film.mkv", &mkv).await;
    let atmos: Vec<_> = (read.audio.iter())
        .map(|track| (track.codec, track.channels, track.atmos))
        .collect();
    assert_eq!(
        atmos,
        [
            (Some(Audio::TrueHd), Some(8), Some(true)),
            (Some(Audio::TrueHd), Some(6), Some(false)),
            (Some(Audio::Eac3), Some(6), Some(true)),
        ]
    );
}

/// #2630: an E-AC-3 7.1 access unit is read to its end, a 5.1 independent substream and
/// a dependent one adding Lrs/Rrs. Atmos comes from whichever substream's JOC flag states
/// it; a unit cut inside its dependent substream states none.
///
/// Mutation: the dependent substream's JOC flag dropped: the second track reads false.
/// `whole` ignored: the cut track reads true.
#[tokio::test]
async fn an_eac3_seven_one_track_reads_eight_channels_and_atmos_from_either_substream() {
    let rears = Some(1 << (15 - 6));
    let unit = |independent, dependent| {
        [
            frame::eac3(7, true, None, independent),
            frame::eac3(2, false, rears, dependent),
        ]
        .concat()
    };
    let mut cut = unit(true, false);
    cut.truncate(cut.len() - 100);
    let tracks = [
        unit(true, false),
        unit(false, true),
        unit(false, false),
        cut,
    ]
    .map(|frame| Track {
        codec: "A_EAC3",
        frame,
        ..Track::default()
    });
    let mkv = testing::matroska_tracks(remux(), None, &tracks);
    let read = tracks_of("film.mkv", &mkv).await;
    let audio: Vec<_> = (read.audio.iter())
        .map(|track| (track.channels, track.atmos))
        .collect();
    assert_eq!(
        audio,
        [
            (Some(8), Some(true)),
            (Some(8), Some(true)),
            (Some(8), Some(false)),
            (Some(8), None),
        ]
    );
}

/// #2625: MP4's first audio sample reads as Matroska's first block: a `dtsh` track's DTS-HD
/// MA, an `mlpa` track's Atmos.
///
/// Mutation: `other_track` reading no first sample: reads DTS and no Atmos.
#[tokio::test]
async fn an_mp4_dts_and_truehd_track_read_their_first_sample() {
    let tracks = [
        Track {
            codec: "dtsh",
            channels: Some(6),
            frame: frame::dts(9, Some((8, &[&frame::xll(false)]))),
            ..Track::default()
        },
        Track {
            codec: "mlpa",
            channels: Some(2),
            frame: frame::truehd(0b100_1111, true),
            ..Track::default()
        },
    ];
    let mp4 = testing::mp4_tracks(Video::uhd(), None, &tracks);
    let read = tracks_of("film.mp4", &mp4).await;
    let audio: Vec<_> = (read.audio.iter())
        .map(|track| (track.codec, track.channels, track.atmos))
        .collect();
    assert_eq!(
        audio,
        [
            (Some(Audio::DtsHdMa), Some(8), None),
            (Some(Audio::TrueHd), Some(8), Some(true)),
        ]
    );
}

/// #2625: a track's kinds from Matroska's flags, else from the whole word in its name.
///
/// Mutation: `kinds_from_names` matching inside a word: "Unforced" reads forced.
#[tokio::test]
async fn subtitle_and_audio_kinds_come_from_flags_else_from_the_whole_word_in_the_name() {
    let subtitle_named = |name, hearing_impaired| Track {
        subtitles: true,
        codec: "S_HDMV/PGS",
        forced: Some(false),
        hearing_impaired,
        name,
        ..Track::default()
    };
    let tracks = [
        subtitle_named(Some("English (Forced)"), None),
        subtitle_named(Some("English SDH"), None),
        subtitle_named(Some("Hearing-Impaired"), None),
        subtitle_named(None, Some(true)),
        subtitle_named(Some("Unforced"), None),
        Track {
            codec: "A_AC3",
            name: Some("Director's Commentary"),
            ..Track::default()
        },
        Track {
            codec: "A_AC3",
            commentary: Some(true),
            ..Track::default()
        },
    ];
    let mkv = testing::matroska_tracks(Video::uhd(), None, &tracks);
    let read = tracks_of("film.mkv", &mkv).await;
    let kinds: Vec<_> = (read.subtitles.iter())
        .map(|track| (track.forced, track.hearing_impaired, track.commentary))
        .collect();
    assert_eq!(
        kinds,
        [
            (Some(true), None, None),
            (Some(false), Some(true), None),
            (Some(false), Some(true), None),
            (Some(false), Some(true), None),
            (Some(false), None, None),
        ]
    );
    let commentary: Vec<_> = read.audio.iter().map(|track| track.commentary).collect();
    assert_eq!(commentary, [Some(true), Some(true)]);
}
