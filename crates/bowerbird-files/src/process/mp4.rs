//! MP4 and QuickTime (ISO BMFF): `mvhd`'s duration, the first video track's `tkhd` picture
//! size and its sample entry's color (`colr`, Dolby Vision, the codec, its configuration's
//! sequence header, the track's first frame), each track's codec, `mdhd` language and
//! `udta/name`, and the `©nam` and `©day` items of `moov/meta` and `moov/udta/meta`. Boxes
//! are walked by seeking, a fixed number of levels deep; of the sample tables and `mdat` only
//! the first sample is read.

use std::io::{Read, Seek};
use std::time::Duration;

use bowerbird_core::plugin::{
    AudioTrack, Color, Container, Picture, SubtitleFormat, SubtitleTrack, Tracks, VideoTrack,
    language_tag, track_name,
};
use bowerbird_core::{Audio, Codec};

use crate::process::audio_frame;
use crate::process::bounded_file::BoundedFile;
use crate::process::color::{DOLBY_VISION, StreamColor, color};
use crate::process::first_frame::{self, Units};
use crate::process::header_reader::{non_empty, year};
use crate::process::sequence_header::{self, Record};
use crate::process::tracks::{frame_rate, keep};

/// The longest text item read; a title is short, cover art is not text.
const TEXT: u64 = 64 << 10;

pub(crate) fn read<R: Read + Seek>(file: &mut BoundedFile<R>) -> Result<Container, String> {
    let end = file.len();
    let mut at = 0;
    let moov = loop {
        let found = next_box(file, at, end)?.ok_or("no moov box")?;
        if &found.kind == b"moov" {
            break found;
        }
        at = found.end;
    };
    let mut duration = None;
    let mut video = None;
    let mut tracks = Tracks::default();
    let mut tags = [Tags::default(), Tags::default()];
    for child in boxes(file, &moov)? {
        match &child.kind {
            b"mvhd" => duration = Some(movie_duration(file, &child)?),
            // A trak past the first video one does not parse: its track is left out, as
            // before tracks were read.
            b"trak" => {
                let Some(read) = (match video {
                    None => Some(trak(file, &child)?),
                    Some(_) => trak(file, &child).ok(),
                }) else {
                    continue;
                };
                if video.is_none()
                    && let Some(found) = video_track(file, &read)?
                {
                    video = Some(found);
                    continue;
                }
                match other_track(file, read) {
                    Ok(Some(OtherTrack::Audio(track))) => keep(&mut tracks.audio, track),
                    Ok(Some(OtherTrack::Subtitle(track))) => keep(&mut tracks.subtitles, track),
                    _ => {}
                }
            }
            b"meta" => tags[0] = meta_tags(file, &child)?,
            b"udta" => {
                for meta in boxes(file, &child)? {
                    if &meta.kind == b"meta" {
                        tags[1] = meta_tags(file, &meta)?;
                    }
                }
            }
            _ => {}
        }
    }
    let duration = duration.ok_or("no mvhd box")?;
    let [moov_tags, udta_tags] = tags;
    let (picture, color) = video
        .as_ref()
        .map_or((None, None), |(picture, color, _)| (Some(*picture), *color));
    tracks.video = video.map(|(_, _, track)| track);
    Ok(Container {
        duration,
        picture,
        color,
        tracks,
        title: moov_tags.title.or(udta_tags.title),
        year: moov_tags.year.or(udta_tags.year),
        ..Container::default()
    })
}

/// Boxes a file may start with; anything else is no MP4 file.
const FIRST: &[&[u8; 4]] = &[
    b"ftyp", b"moov", b"mdat", b"wide", b"free", b"skip", b"pnot",
];

/// Where the top-level boxes say the file ends, when one runs past its end; `None` when
/// they fit, or this is no MP4 file.
pub(crate) fn declared_end<R: Read + Seek>(file: &mut BoundedFile<R>) -> Option<u64> {
    let mut at = 0;
    while file.len().saturating_sub(at) >= 8 {
        let bytes = file.header(at, 16).ok()?;
        let kind: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
        if (at == 0 && !FIRST.contains(&&kind))
            || !kind.iter().all(|b| b.is_ascii_graphic() || *b == 0xA9)
        {
            return None;
        }
        let size = match be32(&bytes, 0)? {
            0 => return None,
            1 => be64(&bytes, 8)?,
            size => u64::from(size),
        };
        if size < 8 {
            return None;
        }
        let end = at.checked_add(size)?;
        if end > file.len() {
            return Some(end);
        }
        at = end;
    }
    None
}

struct BoxHeader {
    kind: [u8; 4],
    body: u64,
    end: u64,
}

/// The box at `at`, which must end by `end`; `None` when nothing is left.
fn next_box<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    at: u64,
    end: u64,
) -> Result<Option<BoxHeader>, String> {
    // QuickTime may close a list with four zero bytes.
    if end.saturating_sub(at) < 8 {
        return Ok(None);
    }
    let bytes = file.header(at, 16)?;
    let size = be32(&bytes, 0).ok_or("cut short in a box header")?;
    let kind: [u8; 4] = bytes
        .get(4..8)
        .and_then(|k| k.try_into().ok())
        .ok_or("cut short in a box header")?;
    let (size, header) = match size {
        0 => (end - at, 8),
        1 => (be64(&bytes, 8).ok_or("cut short in a box header")?, 16),
        size => (u64::from(size), 8),
    };
    let name = String::from_utf8_lossy(&kind).into_owned();
    if size < header {
        return Err(format!("box {name} is smaller than its header"));
    }
    let box_end = at
        .checked_add(size)
        .filter(|&box_end| box_end <= end)
        .ok_or_else(|| format!("box {name} runs past its parent"))?;
    Ok(Some(BoxHeader {
        kind,
        body: at + header,
        end: box_end,
    }))
}

fn boxes<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    parent: &BoxHeader,
) -> Result<Vec<BoxHeader>, String> {
    children(file, parent.body, parent.end)
}

fn children<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    mut at: u64,
    end: u64,
) -> Result<Vec<BoxHeader>, String> {
    let mut found = Vec::new();
    while let Some(child) = next_box(file, at, end)? {
        at = child.end;
        found.push(child);
    }
    Ok(found)
}

/// A body's first `length` bytes, fewer when it is shorter.
fn body<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    of: &BoxHeader,
    length: u64,
) -> Result<Vec<u8>, String> {
    file.read(of.body, length.min(of.end - of.body))
}

/// A fragmented MP4 may leave the duration 0; that is unknown, not a sample.
fn movie_duration<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    mvhd: &BoxHeader,
) -> Result<Option<Duration>, String> {
    let bytes = body(file, mvhd, 32)?;
    let (timescale, duration) = match bytes.first() {
        Some(1) => (be32(&bytes, 20), be64(&bytes, 24)),
        _ => (be32(&bytes, 12), be32(&bytes, 16).map(u64::from)),
    };
    let (timescale, duration) = timescale.zip(duration).ok_or("a short mvhd box")?;
    Ok((timescale > 0 && duration > 0)
        .then(|| Duration::try_from_secs_f64(duration as f64 / f64::from(timescale)).ok())
        .flatten())
}

/// What a `trak` states, read once for every kind of track.
struct Trak {
    picture: Option<Picture>,
    /// `tkhd`'s enabled flag, which muxers set on the default track of each kind.
    enabled: Option<bool>,
    /// `mdhd`'s units a second.
    timescale: Option<u32>,
    language: Option<String>,
    handler: Option<[u8; 4]>,
    minf: Option<BoxHeader>,
    name: Option<String>,
}

fn trak<R: Read + Seek>(file: &mut BoundedFile<R>, trak: &BoxHeader) -> Result<Trak, String> {
    let mut found = Trak {
        picture: None,
        enabled: None,
        timescale: None,
        language: None,
        handler: None,
        minf: None,
        name: None,
    };
    for child in boxes(file, trak)? {
        match &child.kind {
            b"tkhd" => {
                let bytes = body(file, &child, 96)?;
                found.enabled = bytes.get(3).map(|flags| flags & 1 != 0);
                let at = if bytes.first() == Some(&1) { 88 } else { 76 };
                // 16.16 fixed point.
                let width = be32(&bytes, at).ok_or("a short tkhd box")?;
                let height = be32(&bytes, at + 4).ok_or("a short tkhd box")?;
                found.picture = Some(Picture {
                    width: width >> 16,
                    height: height >> 16,
                });
            }
            b"mdia" => {
                for inner in boxes(file, &child)? {
                    match &inner.kind {
                        b"hdlr" => {
                            let bytes = body(file, &inner, 12)?;
                            found.handler = bytes.get(8..12).and_then(|k| k.try_into().ok());
                        }
                        b"mdhd" => {
                            let bytes = body(file, &inner, 32)?;
                            let (scale, language) = match bytes.first() {
                                Some(1) => (20, 32),
                                _ => (12, 20),
                            };
                            found.timescale = be32(&bytes, scale).filter(|scale| *scale > 0);
                            found.language = be16(&bytes, language).and_then(mdhd_language);
                        }
                        // `hdlr` usually comes first; a `minf` before it is not read.
                        b"minf" if found.handler.is_some() => found.minf = Some(inner),
                        _ => {}
                    }
                }
            }
            b"udta" => {
                for inner in boxes(file, &child)? {
                    if &inner.kind == b"name" {
                        let bytes = body(file, &inner, NAME)?;
                        found.name = track_name(&String::from_utf8_lossy(&bytes));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(found)
}

/// The most of a track name box read.
const NAME: u64 = 1024;

/// `mdhd`'s language: three letters packed in five bits each. Under 0x400 it is a
/// Macintosh code, left unknown: muxers zero-fill an unset language, and 0 would read English.
fn mdhd_language(packed: u16) -> Option<String> {
    match packed {
        0x400.. => {
            let letter = |shift: u16| char::from(((packed >> shift) & 0x1F) as u8 + 0x60);
            language_tag(
                &[letter(10), letter(5), letter(0)]
                    .iter()
                    .collect::<String>(),
            )
        }
        _ => None,
    }
}

/// `tkhd`'s picture size, the sample entry's color and the video track's facts when
/// `mdia/hdlr` names the track video.
fn video_track<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    trak: &Trak,
) -> Result<Option<(Picture, Option<Color>, VideoTrack)>, String> {
    let (Some(picture), Some(b"vide")) = (trak.picture, trak.handler.as_ref()) else {
        return Ok(None);
    };
    // A sound entry is laid out otherwise, and a color box that does not parse leaves the
    // color unknown.
    let sample = match &trak.minf {
        Some(minf) => video_sample(file, minf).ok().flatten(),
        None => None,
    };
    let Some(sample) = sample else {
        return Ok(Some((picture, None, VideoTrack::default())));
    };
    let video = VideoTrack {
        codec: sample.codec,
        bit_depth: sample.bits,
        frame_rate: sample
            .frame_units
            .zip(trak.timescale)
            .and_then(|(units, scale)| frame_rate(u64::from(units), u64::from(scale))),
    };
    Ok(Some((picture, sample.color, video)))
}

/// The longest Dolby Vision configuration record read; it is 24 bytes.
const RECORD: u64 = 64;
/// The most of a codec configuration record read; its parameter sets are a few hundred
/// bytes.
const CONFIG: u64 = 64 << 10;

/// What a video track's first sample entry and sample tables state.
struct VideoSample {
    color: Option<Color>,
    codec: Option<Codec>,
    bits: Option<u8>,
    /// Each sample's length in `mdhd` units, when `stts` gives them all one.
    frame_units: Option<u32>,
}

/// The sample tables of `minf/stbl` and its `stsd`'s first entry.
fn sample_entry<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    minf: &BoxHeader,
) -> Result<Option<(Vec<BoxHeader>, BoxHeader)>, String> {
    let Some(stbl) = boxes(file, minf)?.into_iter().find(|b| &b.kind == b"stbl") else {
        return Ok(None);
    };
    let tables = boxes(file, &stbl)?;
    let Some(stsd) = tables.iter().find(|b| &b.kind == b"stsd") else {
        return Ok(None);
    };
    // A full box, then the entry count.
    let entry = next_box(file, stsd.body + 8, stsd.end)?;
    Ok(entry.map(|entry| (tables, entry)))
}

/// What `minf/stbl/stsd`'s first sample entry says in its `colr`, Dolby Vision and codec
/// configuration boxes, and `stts` of the frame rate.
fn video_sample<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    minf: &BoxHeader,
) -> Result<Option<VideoSample>, String> {
    let Some((tables, entry)) = sample_entry(file, minf)? else {
        return Ok(None);
    };
    let table = |kind: &[u8; 4]| tables.iter().find(|b| &b.kind == kind);
    let mut transfer = None;
    let mut dolby_vision = None;
    let (mut stream, mut units) = match &entry.kind {
        // MPEG-4 part 2, or MPEG-1/2 as its `esds` names them; VC-1. Part 2's rare Studio
        // profile can carry 10 or 12 bits and reads wrong here.
        b"mp4v" | b"vc-1" => (StreamColor::EIGHT_BITS, None),
        b"vp09" => (StreamColor::default(), Some(Units::Vp9)),
        _ => (StreamColor::default(), None),
    };
    let mut codec = match &entry.kind {
        b"avc1" | b"avc3" | b"dvav" | b"dva1" => Some(Codec::H264),
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => Some(Codec::H265),
        b"av01" | b"dav1" => Some(Codec::Av1),
        b"vp09" => Some(Codec::Vp9),
        b"vc-1" => Some(Codec::Vc1),
        _ => None,
    };
    // A visual sample entry's own fields take 78 bytes before its boxes.
    for child in children(file, entry.body + 78, entry.end)? {
        let record = match &child.kind {
            b"hvcC" => Some(Record::Hevc),
            b"avcC" => Some(Record::H264),
            b"av1C" => Some(Record::Av1),
            _ => None,
        };
        if let Some(record) = record {
            let bytes = body(file, &child, CONFIG)?;
            stream = sequence_header::record_color(record, &bytes);
            units = match record {
                Record::Hevc => sequence_header::hvcc_length_size(&bytes)
                    .map(|size| Units::Nal(sequence_header::Syntax::Hevc, size)),
                Record::H264 => sequence_header::avcc_length_size(&bytes)
                    .map(|size| Units::Nal(sequence_header::Syntax::H264, size)),
                Record::Av1 => Some(Units::Av1),
            };
        } else if &child.kind == b"colr" {
            let bytes = body(file, &child, 10)?;
            // `nclx` (ISO) or `nclc` (QuickTime): primaries, then transfer.
            if matches!(bytes.get(..4), Some(b"nclx" | b"nclc")) {
                transfer = be16(&bytes, 6).map(u64::from);
            }
        } else if DOLBY_VISION.contains(&&child.kind) {
            dolby_vision = Some(body(file, &child, RECORD)?);
        } else if &child.kind == b"esds" && &entry.kind == b"mp4v" {
            codec = match es_config(&body(file, &child, CONFIG)?).map(|config| config.object) {
                Some(0x20) => Some(Codec::Mpeg4Part2),
                Some(0x60..=0x65) => Some(Codec::Mpeg2),
                Some(0x6A) => Some(Codec::Mpeg1),
                _ => None,
            };
        }
    }
    // A first sample that does not parse says nothing; the headers still read.
    let frame = match (units, table(b"stsz"), table(b"stco").or(table(b"co64"))) {
        (Some(units), Some(sizes), Some(offsets)) => first_sample(file, sizes, offsets)
            .ok()
            .flatten()
            .and_then(|(at, size)| {
                first_frame::read(file, at, at.saturating_add(size), units).ok()
            }),
        _ => None,
    };
    let stream = stream.or(frame.unwrap_or_default().stream);
    let frame_units = match table(b"stts") {
        // A full box and the entry count, then each run's sample count and length.
        Some(stts) => {
            let bytes = body(file, stts, 16)?;
            (be32(&bytes, 4) == Some(1))
                .then(|| be32(&bytes, 12))
                .flatten()
                .filter(|units| *units > 0)
        }
        None => None,
    };
    Ok(Some(VideoSample {
        color: color(
            transfer,
            dolby_vision.as_deref(),
            stream,
            frame.map(|frame| frame.color),
        ),
        codec,
        bits: stream.bits,
        frame_units,
    }))
}

/// An audio or subtitle track, as its `hdlr` names it.
fn other_track<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    trak: Trak,
) -> Result<Option<OtherTrack>, String> {
    let (tables, entry) = match &trak.minf {
        Some(minf) => sample_entry(file, minf)?.unzip(),
        None => (None, None),
    };
    let kind = entry.as_ref().map(|entry| entry.kind);
    match trak.handler.as_ref() {
        Some(b"soun") => {
            let mut sound = match &entry {
                Some(entry) => sound(file, entry)?,
                None => AudioTrack::default(),
            };
            if audio_frame::wanted(sound.codec) {
                let tables = tables.unwrap_or_default();
                let table = |kind: &[u8; 4]| tables.iter().find(|b| &b.kind == kind);
                // A first sample that does not read says nothing; the track still reads.
                let sample = match (table(b"stsz"), table(b"stco").or(table(b"co64"))) {
                    (Some(sizes), Some(offsets)) => {
                        first_sample(file, sizes, offsets).ok().flatten()
                    }
                    _ => None,
                };
                let data = sample.and_then(|(at, size)| {
                    let length = size
                        .min(audio_frame::HEAD)
                        .min(file.len().saturating_sub(at));
                    file.read(at, length).ok()
                });
                if let Some(data) = data {
                    sound = audio_frame::read(sound.codec, &data).over(sound);
                }
            }
            Ok(Some(OtherTrack::Audio(AudioTrack {
                language: trak.language,
                default: trak.enabled,
                name: trak.name,
                ..sound
            })))
        }
        Some(b"sbtl" | b"subt" | b"text") => {
            let format = match kind.as_ref() {
                Some(b"tx3g" | b"text") => Some(SubtitleFormat::TimedText),
                Some(b"wvtt") => Some(SubtitleFormat::WebVtt),
                _ => None,
            };
            // Apple's tx3g display flag: every sample forced. Without it some may be.
            let forced = match (&entry, kind.as_ref()) {
                (Some(entry), Some(b"tx3g")) => {
                    let bytes = body(file, entry, 12)?;
                    be32(&bytes, 8)
                        .filter(|flags| flags & 0x8000_0000 != 0)
                        .map(|_| true)
                }
                _ => None,
            };
            Ok(Some(OtherTrack::Subtitle(SubtitleTrack {
                format,
                language: trak.language,
                forced,
                default: trak.enabled,
                name: trak.name,
                ..SubtitleTrack::default()
            })))
        }
        _ => Ok(None),
    }
}

enum OtherTrack {
    Audio(AudioTrack),
    Subtitle(SubtitleTrack),
}

/// A sound sample entry's codec, channels and Atmos.
fn sound<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    entry: &BoxHeader,
) -> Result<AudioTrack, String> {
    use Audio as A;
    let head = body(file, entry, 44)?;
    // QuickTime's sound entry versions 1 and 2 add fields before the boxes; version 2 moves
    // the channel count.
    let (boxes_at, stated) = match be16(&head, 8) {
        Some(1) => (44, be16(&head, 16).map(u32::from)),
        Some(2) => (64, be32(&head, 40)),
        _ => (28, be16(&head, 16).map(u32::from)),
    };
    let mut channels = stated.and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0);
    let mut atmos = None;
    let mut codec = match &entry.kind {
        b"ac-3" => Some(A::Ac3),
        b"ec-3" => Some(A::Eac3),
        b"dtsc" | b"dtsh" => Some(A::Dts),
        b"dtsl" => Some(A::DtsHdMa),
        b"dtse" => Some(A::DtsExpress),
        b"dtsx" => Some(A::DtsX),
        b"mlpa" => Some(A::TrueHd),
        b"fLaC" => Some(A::Flac),
        b"Opus" => Some(A::Opus),
        b".mp3" => Some(A::Mp3),
        b"lpcm" | b"sowt" | b"twos" | b"ipcm" | b"fpcm" | b"in24" | b"in32" | b"fl32" | b"fl64"
        | b"raw " => Some(A::Pcm),
        _ => None,
    };
    let start = entry.body.saturating_add(boxes_at);
    for child in children(file, start, entry.end).unwrap_or_default() {
        match &child.kind {
            b"esds" if &entry.kind == b"mp4a" => {
                let config = es_config(&body(file, &child, CONFIG)?);
                // MPEG-1 and MPEG-2 audio (0x6B, 0x69) name no layer here.
                codec = match config.as_ref().map(|config| config.object) {
                    Some(0x40 | 0x66..=0x68) => Some(A::Aac),
                    Some(0xA5) => Some(A::Ac3),
                    Some(0xA6) => Some(A::Eac3),
                    _ => None,
                };
                if codec == Some(A::Aac)
                    && let Some(from_config) = config.and_then(|config| config.aac_channels)
                {
                    channels = Some(from_config);
                }
            }
            b"dac3" => {
                let bytes = body(file, &child, 3)?;
                if let [first, second, third] = bytes[..] {
                    let bits = u32::from_be_bytes([0, first, second, third]);
                    channels = Some(ac3_channels((bits >> 11) & 7, (bits >> 10) & 1 != 0));
                }
            }
            b"dec3" => {
                let (from_config, joc) = dec3(&body(file, &child, 64)?);
                channels = from_config.or(channels);
                atmos = joc;
            }
            _ => {}
        }
    }
    Ok(AudioTrack {
        codec,
        channels,
        atmos,
        ..AudioTrack::default()
    })
}

/// Full-range channels of an AC-3 `acmod`, with the LFE.
fn ac3_channels(acmod: u32, lfe: bool) -> u8 {
    const FULL: [u8; 8] = [2, 1, 2, 3, 3, 4, 4, 5];
    FULL.get(acmod as usize).copied().unwrap_or(0) + u8::from(lfe)
}

/// `dec3`'s first independent substream's channels with its dependent one's, and the JOC
/// flag that marks Atmos where the box carries its extension.
fn dec3(bytes: &[u8]) -> (Option<u8>, Option<bool>) {
    // chan_loc, from its high bit: Lc/Rc, Lrs/Rrs, Cs, Ts, Lsd/Rsd, Lw/Rw, Lvh/Rvh, Cvh,
    // LFE2.
    const ADDED: [u8; 9] = [2, 2, 1, 1, 2, 2, 2, 1, 1];
    let Some(count) = bytes.get(1).map(|byte| usize::from(byte & 7) + 1) else {
        return (None, None);
    };
    let mut at = 2;
    let mut channels = None;
    for index in 0..count {
        let (Some(&modes), Some(&dependents)) = (bytes.get(at + 1), bytes.get(at + 2)) else {
            return (channels, None);
        };
        let mut found = ac3_channels(u32::from((modes >> 1) & 7), modes & 1 != 0);
        if (dependents >> 1) & 0xF == 0 {
            at += 3;
        } else {
            let Some(&low) = bytes.get(at + 3) else {
                return (channels, None);
            };
            let location = (u16::from(dependents & 1) << 8) | u16::from(low);
            for (bit, added) in ADDED.iter().enumerate() {
                if location & (1 << (8 - bit)) != 0 {
                    found = found.saturating_add(*added);
                }
            }
            at += 4;
        }
        if index == 0 {
            channels = Some(found);
        }
    }
    // The extension's last bit: flag_ec3_extension_type_a, Dolby's Atmos JOC.
    (channels, bytes.get(at).map(|flags| flags & 1 != 0))
}

/// What an `esds` box's decoder configuration states.
struct EsConfig {
    /// ISO 14496-1's objectTypeIndication.
    object: u8,
    /// AAC's channelConfiguration, where it names a layout.
    aac_channels: Option<u8>,
}

/// The ES descriptor after `esds`'s version and flags.
fn es_config(bytes: &[u8]) -> Option<EsConfig> {
    let (tag, es, _) = descriptor(bytes.get(4..)?)?;
    if tag != 0x03 {
        return None;
    }
    let flags = *es.get(2)?;
    let mut at = 3;
    if flags & 0x80 != 0 {
        at += 2;
    }
    if flags & 0x40 != 0 {
        at += 1 + usize::from(*es.get(at)?);
    }
    if flags & 0x20 != 0 {
        at += 2;
    }
    let (tag, config, _) = descriptor(es.get(at..)?)?;
    if tag != 0x04 {
        return None;
    }
    let object = *config.first()?;
    let aac_channels = descriptor(config.get(13..)?)
        .filter(|(tag, _, _)| *tag == 0x05)
        .and_then(|(_, specific, _)| aac_channels(specific));
    Some(EsConfig {
        object,
        aac_channels,
    })
}

/// A descriptor's tag, body and length in all; its size is up to four 7-bit bytes.
fn descriptor(bytes: &[u8]) -> Option<(u8, &[u8], usize)> {
    let tag = *bytes.first()?;
    let mut size = 0usize;
    let mut at = 1;
    loop {
        let byte = *bytes.get(at)?;
        size = (size << 7) | usize::from(byte & 0x7F);
        at += 1;
        if byte & 0x80 == 0 || at == 5 {
            break;
        }
    }
    let body = bytes.get(at..at.checked_add(size)?)?;
    Some((tag, body, at + size))
}

/// AudioSpecificConfig's channelConfiguration as channels: 7 is 7.1; 0, a layout in the
/// stream, is not known.
fn aac_channels(config: &[u8]) -> Option<u8> {
    let bits = u32::from_be_bytes([
        *config.first()?,
        config.get(1).copied().unwrap_or(0),
        config.get(2).copied().unwrap_or(0),
        config.get(3).copied().unwrap_or(0),
    ]);
    let mut at = 5;
    if bits >> 27 == 31 {
        at += 6;
    }
    let frequency = (bits >> (32 - at - 4)) & 0xF;
    at += 4;
    if frequency == 15 {
        // 24 bits of frequency would run past these four bytes.
        return None;
    }
    match (bits >> (32 - at - 4)) & 0xF {
        n @ 1..=6 => Some(n as u8),
        7 => Some(8),
        _ => None,
    }
}

/// Where the track's first sample starts and its size, from `stsz` and `stco` or `co64`;
/// `None` for a fragmented file, whose samples these tables do not list.
fn first_sample<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    sizes: &BoxHeader,
    offsets: &BoxHeader,
) -> Result<Option<(u64, u64)>, String> {
    // Full boxes: the sample size shared by all or 0, the count, then each size.
    let stsz = body(file, sizes, 16)?;
    let size = match be32(&stsz, 4) {
        Some(0) if be32(&stsz, 8).is_some_and(|count| count > 0) => be32(&stsz, 12),
        Some(0) => None,
        size => size,
    };
    // The entry count, then each chunk's offset.
    let table = body(file, offsets, 16)?;
    let offset = match (&offsets.kind, be32(&table, 4)) {
        (_, None | Some(0)) => None,
        (b"co64", _) => be64(&table, 8),
        _ => be32(&table, 8).map(u64::from),
    };
    Ok(offset.zip(size.map(u64::from)))
}

#[derive(Default)]
struct Tags {
    title: Option<String>,
    year: Option<u16>,
}

fn meta_tags<R: Read + Seek>(file: &mut BoundedFile<R>, meta: &BoxHeader) -> Result<Tags, String> {
    // ISO's meta is a full box; QuickTime's has no version and starts with its hdlr.
    let peek = body(file, meta, 8)?;
    let start = if peek.get(4..8) == Some(b"hdlr") {
        meta.body
    } else {
        meta.body + 4
    };
    let mut tags = Tags::default();
    for ilst in children(file, start, meta.end)? {
        if &ilst.kind != b"ilst" {
            continue;
        }
        for item in boxes(file, &ilst)? {
            let is_title = &item.kind == b"\xA9nam";
            if !is_title && &item.kind != b"\xA9day" {
                continue;
            }
            for data in boxes(file, &item)? {
                // Type and locale, then the value.
                if &data.kind != b"data" || data.end - data.body > TEXT {
                    continue;
                }
                let bytes = body(file, &data, TEXT)?;
                let text = String::from_utf8_lossy(bytes.get(8..).unwrap_or_default());
                if is_title {
                    tags.title = tags.title.or_else(|| non_empty(text.into_owned()));
                } else {
                    tags.year = tags.year.or_else(|| year(&text));
                }
            }
        }
    }
    Ok(tags)
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn be64(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}
