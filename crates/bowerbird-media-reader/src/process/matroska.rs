//! Matroska and WebM: Info's duration and title, the first video track's picture size and
//! color (its Colour, Dolby Vision mapping, codec, CodecPrivate's sequence header and its
//! first frame), every track entry's codec, language and flags, and the Segment's tags.
//! Only Info, Tracks, Tags and SeekHead are read, each by a fixed number of levels, and the
//! first Cluster's first video block; everything else (Chapters, Attachments, later
//! Clusters) is skipped by seeking.

use std::io::{Read, Seek};
use std::time::Duration;

use bowerbird_core::plugin::{
    AudioTrack, Container, Picture, SubtitleFormat, SubtitleTrack, VideoTrack, language_tag,
    track_name,
};
use bowerbird_core::{Audio, Codec};

use crate::process::audio_frame;
use crate::process::bounded_file::BoundedFile;
use crate::process::color::{DOLBY_VISION, StreamColor, color, eight_bit_fourcc};
use crate::process::first_frame::{self, Units};
use crate::process::header_reader::{non_empty, year};
use crate::process::sequence_header::{self, Record};
use crate::process::tracks::{fourcc_codec, frame_rate, keep, wave_codec};

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const SEEK_HEAD: u32 = 0x114D_9B74;
const SEEK: u32 = 0x4DBB;
const SEEK_ID: u32 = 0x53AB;
const SEEK_POSITION: u32 = 0x53AC;
const INFO: u32 = 0x1549_A966;
const TIMESTAMP_SCALE: u32 = 0x2A_D7B1;
const DURATION: u32 = 0x4489;
const TITLE: u32 = 0x7BA9;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const VIDEO: u32 = 0xE0;
const PIXEL_WIDTH: u32 = 0xB0;
const PIXEL_HEIGHT: u32 = 0xBA;
const COLOUR: u32 = 0x55B0;
const TRANSFER_CHARACTERISTICS: u32 = 0x55BA;
const BITS_PER_CHANNEL: u32 = 0x55B2;
const TRACK_TYPE: u32 = 0x83;
const FLAG_DEFAULT: u32 = 0x88;
const FLAG_FORCED: u32 = 0x55AA;
const FLAG_HEARING_IMPAIRED: u32 = 0x55AB;
const FLAG_COMMENTARY: u32 = 0x55AF;
const NAME: u32 = 0x536E;
const LANGUAGE: u32 = 0x22_B59C;
const LANGUAGE_BCP47: u32 = 0x22_B59D;
const AUDIO: u32 = 0xE1;
const CHANNELS: u32 = 0x9F;
const DEFAULT_DURATION: u32 = 0x23_E383;
const BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
const BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
const BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;
const TAGS: u32 = 0x1254_C367;
const TAG: u32 = 0x7373;
const SIMPLE_TAG: u32 = 0x67C8;
const TAG_NAME: u32 = 0x45A3;
const TAG_STRING: u32 = 0x4487;
const CLUSTER: u32 = 0x1F43_B675;
const TRACK_NUMBER: u32 = 0xD7;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;
/// Most elements of the first Cluster looked at for the video's first block: other tracks'
/// blocks come between.
const CLUSTER_ELEMENTS: usize = 64;

/// The longest element header: a 4-byte id and an 8-byte size.
const HEADER: u64 = 12;

pub(crate) fn read<R: Read + Seek>(file: &mut BoundedFile<R>) -> Result<Container, String> {
    let ebml = element_at(file, 0)?.ok_or("an empty file")?;
    if ebml.id != EBML {
        return Err("no EBML header".to_owned());
    }
    let mut at = ebml.end()?;
    let segment = loop {
        let element = element_at(file, at)?.ok_or("no Segment")?;
        if element.id == SEGMENT {
            break element;
        }
        at = element.end()?;
    };
    // A file's head is cut where its frames start, so its Segment may say it is longer.
    let segment_end = segment
        .size
        .and_then(|size| segment.body.checked_add(size))
        .map_or(file.len(), |end| end.min(file.len()));

    let mut bodies = Bodies::default();
    let mut seek_heads = Vec::new();
    let mut at = segment.body;
    let mut cluster = None;
    while at < segment_end {
        let Some(element) = element_at(file, at)? else {
            break;
        };
        if element.id == CLUSTER {
            cluster = Some(element);
            break;
        }
        let end = element.end()?;
        if end > segment_end {
            return Err(format!("element {:X} runs past its Segment", element.id));
        }
        if element.id == SEEK_HEAD {
            seek_heads.push(at);
        }
        bodies.take(file, &element)?;
        at = end;
    }
    let mut followed = Vec::new();
    while let Some(position) = seek_heads.pop() {
        if followed.contains(&position) {
            continue;
        }
        followed.push(position);
        let head = element_at(file, position)?.ok_or("a SeekHead past the end")?;
        if head.id != SEEK_HEAD {
            return Err("a SeekHead entry points at something else".to_owned());
        }
        let body = file.read(head.body, head.size()?)?;
        for (id, position) in seek_entries(&body)? {
            let Some(position) = segment.body.checked_add(position) else {
                continue;
            };
            // A cut-short file's SeekHead still points at the Tags and SeekHead muxers write
            // at its end; Info and Tracks come first, so one past the end is a broken head.
            if position >= file.len() && matches!(id, TAGS | SEEK_HEAD) {
                continue;
            }
            if id == SEEK_HEAD {
                seek_heads.push(position);
            } else if bodies.lacks(id) {
                let element = element_at(file, position)?.ok_or("a SeekHead entry past the end")?;
                if element.id != id {
                    return Err("a SeekHead entry points at something else".to_owned());
                }
                bodies.take(file, &element)?;
            }
        }
    }

    let info = bodies.info.ok_or("no Info")?;
    let mut container = Container::default();
    read_info(&info, &mut container)?;
    let mut audio_numbers = Vec::new();
    if let Some(tracks) = &bodies.tracks {
        let (audio, subtitles) = audio_and_subtitles(tracks)?;
        (audio_numbers, container.tracks.audio) = audio.into_iter().unzip();
        container.tracks.subtitles = subtitles;
    }
    let video_entry = match &bodies.tracks {
        Some(tracks) => video(tracks)?,
        None => None,
    };
    // Each first block the frames are read from; a Cluster that does not parse gives none.
    let mut numbers: Vec<u64> = (container.tracks.audio.iter())
        .zip(&audio_numbers)
        .filter(|(track, _)| audio_frame::wanted(track.codec))
        .filter_map(|(_, number)| *number)
        .collect();
    numbers.extend(video_entry.as_ref().and_then(|track| track.number));
    let blocks = match &cluster {
        Some(cluster) => first_blocks(file, cluster, segment_end, &numbers).unwrap_or_default(),
        None => Vec::new(),
    };
    let block_of = |number: Option<u64>| {
        blocks
            .iter()
            .find(|block| Some(block.track) == number)
            .map(|block| (block.frames, block.end, block.laced))
    };
    for (track, number) in container.tracks.audio.iter_mut().zip(&audio_numbers) {
        if !audio_frame::wanted(track.codec) {
            continue;
        }
        // A laced block's frames follow its lacing header; each reader finds its sync.
        if let Some((frames, end, _)) = block_of(*number) {
            let length = end.saturating_sub(frames).min(audio_frame::HEAD);
            if let Ok(data) = file.read(frames, length) {
                *track = audio_frame::read(track.codec, &data).over(track.clone());
            }
        }
    }
    if let Some(track) = video_entry {
        // A frame that does not parse says nothing; the headers still read. A laced video
        // block is not walked: video is not laced.
        let frame = block_of(track.number)
            .filter(|(_, _, laced)| !laced)
            .zip(track.units)
            .and_then(|((frames, end, _), units)| first_frame::read(file, frames, end, units).ok());
        let stream = track.stream.or(frame.unwrap_or_default().stream);
        container.picture = Some(track.picture);
        container.color = color(
            track.transfer,
            track.dolby_vision,
            stream,
            frame.map(|frame| frame.color),
        );
        container.tracks.video = Some(VideoTrack {
            codec: track.codec,
            bit_depth: stream.bits.or(track.bits_per_channel),
            frame_rate: (track.default_duration).and_then(|nanos| frame_rate(nanos, 1_000_000_000)),
        });
    }
    if let Some(tags) = bodies.tags {
        read_tags(&tags, &mut container)?;
    }
    Ok(container)
}

/// Where the Segment says the file ends; `None` when it does not say (an unknown size) or
/// this is no Matroska file.
pub(crate) fn declared_end<R: Read + Seek>(file: &mut BoundedFile<R>) -> Option<u64> {
    let ebml = element_at(file, 0).ok()??;
    if ebml.id != EBML {
        return None;
    }
    let mut at = ebml.end().ok()?;
    loop {
        let element = element_at(file, at).ok()??;
        if element.id == SEGMENT {
            return element.body.checked_add(element.size?);
        }
        at = element.end().ok()?;
    }
}

/// The bodies of the top-level elements read, each the first one found.
#[derive(Default)]
struct Bodies {
    info: Option<Vec<u8>>,
    tracks: Option<Vec<u8>>,
    tags: Option<Vec<u8>>,
}

impl Bodies {
    fn slot(&mut self, id: u32) -> Option<&mut Option<Vec<u8>>> {
        match id {
            INFO => Some(&mut self.info),
            TRACKS => Some(&mut self.tracks),
            TAGS => Some(&mut self.tags),
            _ => None,
        }
    }

    fn lacks(&self, id: u32) -> bool {
        match id {
            INFO => self.info.is_none(),
            TRACKS => self.tracks.is_none(),
            TAGS => self.tags.is_none(),
            _ => false,
        }
    }

    fn take<R: Read + Seek>(
        &mut self,
        file: &mut BoundedFile<R>,
        element: &Element,
    ) -> Result<(), String> {
        if let Some(slot) = self.slot(element.id)
            && slot.is_none()
        {
            *slot = Some(file.read(element.body, element.size()?)?);
        }
        Ok(())
    }
}

struct Element {
    id: u32,
    body: u64,
    /// `None`: unknown, running to the end of its parent.
    size: Option<u64>,
}

impl Element {
    fn size(&self) -> Result<u64, String> {
        self.size
            .ok_or_else(|| format!("element {:X} has no size", self.id))
    }

    fn end(&self) -> Result<u64, String> {
        self.body
            .checked_add(self.size()?)
            .ok_or_else(|| format!("element {:X} is too large", self.id))
    }
}

/// The element whose header starts at `at`; `None` where the file ends.
fn element_at<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    at: u64,
) -> Result<Option<Element>, String> {
    let bytes = file.header(at, HEADER)?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let (id, size, length) = header(&bytes)?;
    Ok(Some(Element {
        id,
        body: at + length as u64,
        size,
    }))
}

/// An element header's id, size and length.
fn header(bytes: &[u8]) -> Result<(u32, Option<u64>, usize), String> {
    let (id, id_length) = vint(bytes, 4).ok_or("a bad element id")?;
    let (size, size_length) =
        vint(bytes.get(id_length..).unwrap_or_default(), 8).ok_or("a bad element size")?;
    // An id keeps its length marker; a size of all ones is unknown.
    let id = u32::try_from(id | 1 << (7 * id_length)).map_err(|e| e.to_string())?;
    let unknown = (1u64 << (7 * size_length)) - 1;
    Ok((
        id,
        (size != unknown).then_some(size),
        id_length + size_length,
    ))
}

/// An EBML variable-length integer without its length marker, and its length in bytes.
fn vint(bytes: &[u8], longest: usize) -> Option<(u64, usize)> {
    let first = *bytes.first()?;
    let length = first.leading_zeros() as usize + 1;
    if length > longest {
        return None;
    }
    let mut value = u64::from(first) & (0xFF >> length);
    for &byte in bytes.get(1..length)? {
        value = (value << 8) | u64::from(byte);
    }
    Some((value, length))
}

/// Most children one element may have; each takes more memory than its two bytes in the file.
const MAX_CHILDREN: usize = 100_000;

/// The child elements of a body read into memory; each must fit inside it.
fn children(mut body: &[u8]) -> Result<Vec<(u32, &[u8])>, String> {
    let mut found = Vec::new();
    while !body.is_empty() {
        let (id, size, length) = header(body)?;
        let size = size.ok_or_else(|| format!("element {id:X} has no size"))?;
        let rest = body.get(length..).ok_or("cut short in an element header")?;
        let child = usize::try_from(size)
            .ok()
            .and_then(|size| rest.get(..size))
            .ok_or_else(|| format!("element {id:X} runs past its parent"))?;
        if found.len() == MAX_CHILDREN {
            return Err(format!("more than {MAX_CHILDREN} elements in one"));
        }
        found.push((id, child));
        body = rest.get(child.len()..).unwrap_or_default();
    }
    Ok(found)
}

fn seek_entries(body: &[u8]) -> Result<Vec<(u32, u64)>, String> {
    let mut entries = Vec::new();
    for (id, seek) in children(body)? {
        if id != SEEK {
            continue;
        }
        let mut target = None;
        let mut position = None;
        for (id, value) in children(seek)? {
            match id {
                SEEK_ID => target = uint(value).and_then(|id| u32::try_from(id).ok()),
                SEEK_POSITION => position = uint(value),
                _ => {}
            }
        }
        if let (Some(target), Some(position)) = (target, position) {
            entries.push((target, position));
        }
    }
    Ok(entries)
}

fn read_info(info: &[u8], container: &mut Container) -> Result<(), String> {
    let mut scale = 1_000_000;
    let mut duration = None;
    for (id, value) in children(info)? {
        match id {
            TIMESTAMP_SCALE => scale = uint(value).unwrap_or(scale),
            DURATION => duration = float(value),
            TITLE => container.title = non_empty(text(value)),
            _ => {}
        }
    }
    // Duration counts in units of the scale, in nanoseconds.
    container.duration = duration.map(|d| Duration::from_nanos((d * scale as f64) as u64));
    Ok(())
}

/// What the first track with video settings states of its picture and color.
struct VideoEntry<'a> {
    picture: Picture,
    codec: Option<Codec>,
    /// Colour's `BitsPerChannel`.
    bits_per_channel: Option<u8>,
    /// Nanoseconds a frame.
    default_duration: Option<u64>,
    number: Option<u64>,
    transfer: Option<u64>,
    dolby_vision: Option<&'a [u8]>,
    stream: StreamColor,
    /// How its frames carry their units; `None` when they are not read.
    units: Option<Units>,
}

fn video(tracks: &[u8]) -> Result<Option<VideoEntry<'_>>, String> {
    for (id, entry) in children(tracks)? {
        if id != TRACK_ENTRY {
            continue;
        }
        let entry = children(entry)?;
        let Some(&(_, video)) = entry.iter().find(|(id, _)| *id == VIDEO) else {
            continue;
        };
        let mut picture = Picture {
            width: 0,
            height: 0,
        };
        let mut transfer = None;
        let mut bits_per_channel = None;
        for (id, value) in children(video)? {
            let pixels = || uint(value).map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
            match id {
                PIXEL_WIDTH => picture.width = pixels(),
                PIXEL_HEIGHT => picture.height = pixels(),
                COLOUR => {
                    // A malformed Colour is no color, as in MP4: the file still reads.
                    let colour = children(value).unwrap_or_default();
                    let find = |wanted| colour.iter().find(|(id, _)| *id == wanted);
                    transfer = find(TRANSFER_CHARACTERISTICS).and_then(|(_, value)| uint(value));
                    bits_per_channel = find(BITS_PER_CHANNEL)
                        .and_then(|(_, value)| uint(value))
                        .and_then(|bits| u8::try_from(bits).ok())
                        .filter(|bits| *bits > 0);
                }
                _ => {}
            }
        }
        let mut dolby_vision = None;
        for &(id, mapping) in &entry {
            if id != BLOCK_ADDITION_MAPPING {
                continue;
            }
            let Ok(mapping) = children(mapping) else {
                continue;
            };
            let field = |wanted| mapping.iter().find(|(id, _)| *id == wanted).map(|f| f.1);
            let named = field(BLOCK_ADD_ID_TYPE).and_then(uint);
            if DOLBY_VISION
                .iter()
                .any(|name| named == Some(u64::from(u32::from_be_bytes(**name))))
            {
                dolby_vision = Some(field(BLOCK_ADD_ID_EXTRA_DATA).unwrap_or_default());
            }
        }
        let field = |wanted| entry.iter().find(|(id, _)| *id == wanted).map(|f| f.1);
        let private = field(CODEC_PRIVATE).unwrap_or_default();
        let record = |record| sequence_header::record_color(record, private);
        let nal = |syntax, length_size: fn(&[u8]) -> Option<u64>| {
            length_size(private).map(|size| Units::Nal(syntax, size))
        };
        let codec_id = field(CODEC_ID).map(text);
        let codec = match codec_id.as_deref() {
            Some("V_MPEG4/ISO/AVC") => Some(Codec::H264),
            Some("V_MPEGH/ISO/HEVC") => Some(Codec::H265),
            Some("V_AV1") => Some(Codec::Av1),
            Some("V_VP9") => Some(Codec::Vp9),
            Some("V_MPEG1") => Some(Codec::Mpeg1),
            Some("V_MPEG2") => Some(Codec::Mpeg2),
            Some("V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP") => {
                Some(Codec::Mpeg4Part2)
            }
            Some("V_MS/VFW/FOURCC") => private.get(16..20).and_then(fourcc_codec),
            _ => None,
        };
        let (stream, units) = match codec_id.as_deref() {
            Some("V_MPEGH/ISO/HEVC") => (
                record(Record::Hevc),
                nal(
                    sequence_header::Syntax::Hevc,
                    sequence_header::hvcc_length_size,
                ),
            ),
            Some("V_MPEG4/ISO/AVC") => (
                record(Record::H264),
                nal(
                    sequence_header::Syntax::H264,
                    sequence_header::avcc_length_size,
                ),
            ),
            Some("V_AV1") => (record(Record::Av1), Some(Units::Av1)),
            Some("V_VP9") => (StreamColor::default(), Some(Units::Vp9)),
            Some(
                "V_MPEG1" | "V_MPEG2" | "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP",
            ) => (StreamColor::EIGHT_BITS, None),
            // A BITMAPINFOHEADER, its codec's FourCC at 16.
            Some("V_MS/VFW/FOURCC") if private.get(16..20).is_some_and(eight_bit_fourcc) => {
                (StreamColor::EIGHT_BITS, None)
            }
            _ => (StreamColor::default(), None),
        };
        return Ok(Some(VideoEntry {
            picture,
            codec,
            bits_per_channel,
            default_duration: field(DEFAULT_DURATION).and_then(uint),
            number: field(TRACK_NUMBER).and_then(uint),
            transfer,
            dolby_vision,
            stream,
            units,
        }));
    }
    Ok(None)
}

/// Every audio and subtitle track entry, each audio track with its number. Matroska's schema
/// states what an absent element means: `Language` is `eng`, `FlagDefault` 1, `FlagForced`
/// 0, `Channels` 1. mkvmerge leaves out an element equal to its default, so those absences
/// are statements. `FlagHearingImpaired` and `FlagCommentary` have no default.
#[expect(clippy::type_complexity, reason = "one caller unpacks it at once")]
fn audio_and_subtitles(
    tracks: &[u8],
) -> Result<(Vec<(Option<u64>, AudioTrack)>, Vec<SubtitleTrack>), String> {
    const AUDIO_TYPE: u64 = 2;
    const SUBTITLE_TYPE: u64 = 17;
    let mut audio = Vec::new();
    let mut subtitles = Vec::new();
    for (id, entry) in children(tracks)? {
        if id != TRACK_ENTRY {
            continue;
        }
        // A malformed entry loses only itself, never the video track's facts.
        let Ok(entry) = children(entry) else {
            continue;
        };
        let field = |wanted| entry.iter().find(|(id, _)| *id == wanted).map(|f| f.1);
        let flag = |wanted, absent| Some(field(wanted).and_then(uint).map_or(absent, |n| n != 0));
        let stated = |wanted| field(wanted).and_then(uint).map(|n| n != 0);
        let language = match field(LANGUAGE_BCP47) {
            Some(tag) => language_tag(&text(tag)),
            None => language_tag(&field(LANGUAGE).map_or_else(|| "eng".to_owned(), text)),
        };
        let name = field(NAME).and_then(|name| track_name(&text(name)));
        let codec_id = field(CODEC_ID).map(text).unwrap_or_default();
        match field(TRACK_TYPE).and_then(uint) {
            Some(AUDIO_TYPE) => {
                let settings = field(AUDIO)
                    .map(|audio| children(audio).unwrap_or_default())
                    .unwrap_or_default();
                let channels = settings
                    .iter()
                    .find(|(id, _)| *id == CHANNELS)
                    .map_or(Some(1), |(_, value)| uint(value))
                    .and_then(|n| u8::try_from(n).ok())
                    .filter(|n| *n > 0);
                // A WAVEFORMATEX: its format tag first.
                let wave = || {
                    let private = field(CODEC_PRIVATE)?;
                    wave_codec(u16::from_le_bytes([*private.first()?, *private.get(1)?]))
                };
                keep(
                    &mut audio,
                    (
                        field(TRACK_NUMBER).and_then(uint),
                        AudioTrack {
                            codec: audio_codec(&codec_id)
                                .or_else(|| (codec_id == "A_MS/ACM").then(wave).flatten()),
                            channels,
                            language,
                            atmos: None,
                            default: flag(FLAG_DEFAULT, true),
                            commentary: stated(FLAG_COMMENTARY),
                            name,
                        },
                    ),
                );
            }
            Some(SUBTITLE_TYPE) => keep(
                &mut subtitles,
                SubtitleTrack {
                    format: subtitle_format(&codec_id),
                    language,
                    forced: flag(FLAG_FORCED, false),
                    hearing_impaired: stated(FLAG_HEARING_IMPAIRED),
                    commentary: stated(FLAG_COMMENTARY),
                    default: flag(FLAG_DEFAULT, true),
                    name,
                },
            ),
            _ => {}
        }
    }
    Ok((audio, subtitles))
}

fn audio_codec(codec_id: &str) -> Option<Audio> {
    use Audio as A;
    Some(match codec_id {
        "A_AC3" | "A_AC3/BSID9" | "A_AC3/BSID10" => A::Ac3,
        "A_EAC3" => A::Eac3,
        // mkvmerge writes `A_DTS` for every kind; the first frame tells them apart.
        "A_DTS" => A::Dts,
        "A_DTS/EXPRESS" => A::DtsExpress,
        "A_DTS/LOSSLESS" => A::DtsHdMa,
        "A_TRUEHD" | "A_MLP" => A::TrueHd,
        "A_FLAC" => A::Flac,
        "A_OPUS" => A::Opus,
        "A_VORBIS" => A::Vorbis,
        "A_MPEG/L3" => A::Mp3,
        "A_MPEG/L2" => A::Mp2,
        "A_PCM/INT/LIT" | "A_PCM/INT/BIG" | "A_PCM/FLOAT/IEEE" => A::Pcm,
        aac if aac.starts_with("A_AAC") => A::Aac,
        _ => return None,
    })
}

fn subtitle_format(codec_id: &str) -> Option<SubtitleFormat> {
    use SubtitleFormat as S;
    Some(match codec_id {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => S::Srt,
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => S::Ass,
        "S_TEXT/WEBVTT" => S::WebVtt,
        "S_HDMV/PGS" => S::Pgs,
        "S_VOBSUB" => S::VobSub,
        "S_DVBSUB" => S::Dvb,
        _ => return None,
    })
}

/// Where each of `numbers`' first block in `cluster` holds its frames: the frames' start,
/// the block's end and whether it is laced. A track with no block there is left out.
fn first_blocks<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    cluster: &Element,
    segment_end: u64,
    numbers: &[u64],
) -> Result<Vec<FirstBlock>, String> {
    // A live muxer leaves a Cluster's size unknown.
    let end = cluster
        .size
        .and_then(|size| cluster.body.checked_add(size))
        .map_or(segment_end, |end| end.min(segment_end));
    let mut found: Vec<FirstBlock> = Vec::new();
    let mut at = cluster.body;
    for _ in 0..CLUSTER_ELEMENTS {
        if at >= end || found.len() == numbers.len() {
            break;
        }
        let Some(element) = element_at(file, at)? else {
            break;
        };
        at = element.end()?;
        let block = match element.id {
            SIMPLE_BLOCK => element,
            BLOCK_GROUP => match block_of(file, &element)? {
                Some(block) => block,
                None => continue,
            },
            _ => continue,
        };
        // The track number, a 2-byte timestamp and the flags.
        let head = file.header(block.body, 8 + 3)?;
        let (track, length) = vint(&head, 8).ok_or("a bad block track number")?;
        let flags = *head.get(length + 2).ok_or("cut short in a block header")?;
        if !numbers.contains(&track) || found.iter().any(|block| block.track == track) {
            continue;
        }
        found.push(FirstBlock {
            track,
            frames: block.body + length as u64 + 3,
            end: block.end()?,
            laced: flags & 0x06 != 0,
        });
    }
    Ok(found)
}

struct FirstBlock {
    track: u64,
    frames: u64,
    end: u64,
    laced: bool,
}

/// A BlockGroup's Block.
fn block_of<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    group: &Element,
) -> Result<Option<Element>, String> {
    let end = group.end()?;
    let mut at = group.body;
    while at < end {
        let Some(child) = element_at(file, at)? else {
            break;
        };
        if child.id == BLOCK {
            return Ok(Some(child));
        }
        at = child.end()?;
    }
    Ok(None)
}

/// Matroska's official tag names, from each Tag's top-level SimpleTags.
fn read_tags(tags: &[u8], container: &mut Container) -> Result<(), String> {
    for (id, tag) in children(tags)? {
        if id != TAG {
            continue;
        }
        for (id, simple) in children(tag)? {
            if id != SIMPLE_TAG {
                continue;
            }
            let mut name = None;
            let mut value = None;
            for (id, field) in children(simple)? {
                match id {
                    TAG_NAME => name = Some(text(field)),
                    TAG_STRING => value = Some(text(field)),
                    _ => {}
                }
            }
            if let (Some(name), Some(value)) = (name, value) {
                apply_tag(&name, value, container);
            }
        }
    }
    Ok(())
}

fn apply_tag(name: &str, value: String, container: &mut Container) {
    match name.to_ascii_uppercase().as_str() {
        "TITLE" if container.title.is_none() => container.title = non_empty(value),
        "DATE_RELEASED" | "DATE_RECORDED" | "DATE" if container.year.is_none() => {
            container.year = year(&value);
        }
        "IMDB" if container.ids.imdb_id.is_none() => {
            container.ids.imdb_id = bowerbird_core::title::imdb_id(&value);
        }
        // `movie/603` as the spec writes it, or a bare number.
        "TMDB" if container.ids.tmdb_id.is_none() => {
            let id = value.trim();
            let id = id.strip_prefix("movie/").unwrap_or(id);
            container.ids.tmdb_id = id.parse().ok().and_then(bowerbird_core::title::number_id);
        }
        _ => {}
    }
}

fn uint(bytes: &[u8]) -> Option<u64> {
    (bytes.len() <= 8).then(|| {
        bytes
            .iter()
            .fold(0u64, |value, &byte| (value << 8) | u64::from(byte))
    })
}

fn float(bytes: &[u8]) -> Option<f64> {
    match bytes.len() {
        4 => Some(f64::from(f32::from_be_bytes(bytes.try_into().ok()?))),
        8 => Some(f64::from_be_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

/// EBML strings may be padded with zero bytes.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_element_of_too_many_children_is_refused() {
        // Void elements of no bytes.
        let body = [0xEC, 0x80].repeat(MAX_CHILDREN + 1);
        assert_eq!(children(&body[2..]).unwrap().len(), MAX_CHILDREN);
        assert!(children(&body).is_err());
    }
}
