//! MP4 and QuickTime (ISO BMFF): `mvhd`'s duration, the first video track's `tkhd` picture
//! size and its sample entry's color (`colr`, Dolby Vision, the codec, its configuration's
//! sequence header, the track's first frame), and the `©nam` and `©day` items of
//! `moov/meta` and `moov/udta/meta`. Boxes are walked by seeking, a fixed number of levels
//! deep; of the sample tables and `mdat` only the first sample is read.

use std::io::{Read, Seek};
use std::time::Duration;

use bowerbird_core::plugin::{Color, Container, Picture};

use crate::bounded_file::BoundedFile;
use crate::color::{DOLBY_VISION, StreamColor, color};
use crate::first_frame::{self, FirstFrame, Units};
use crate::header_reader::{non_empty, year};
use crate::sequence_header::{self, Codec, Record};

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
    let mut tags = [Tags::default(), Tags::default()];
    for child in boxes(file, &moov)? {
        match &child.kind {
            b"mvhd" => duration = Some(movie_duration(file, &child)?),
            b"trak" if video.is_none() => video = video_track(file, &child)?,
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
    let (picture, color) = video.unzip();
    Ok(Container {
        duration,
        picture,
        color: color.flatten(),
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

/// `tkhd`'s picture size and the sample entry's color when `mdia/hdlr` names the track
/// video.
fn video_track<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    trak: &BoxHeader,
) -> Result<Option<(Picture, Option<Color>)>, String> {
    let mut picture = None;
    let mut color = None;
    let mut video = false;
    for child in boxes(file, trak)? {
        match &child.kind {
            b"tkhd" => {
                let bytes = body(file, &child, 96)?;
                let at = if bytes.first() == Some(&1) { 88 } else { 76 };
                // 16.16 fixed point.
                let width = be32(&bytes, at).ok_or("a short tkhd box")?;
                let height = be32(&bytes, at + 4).ok_or("a short tkhd box")?;
                picture = Some(Picture {
                    width: width >> 16,
                    height: height >> 16,
                });
            }
            b"mdia" => {
                for inner in boxes(file, &child)? {
                    match &inner.kind {
                        b"hdlr" => video = body(file, &inner, 12)?.get(8..12) == Some(b"vide"),
                        // `hdlr` usually comes first; a `minf` before it leaves the color
                        // unknown. A sound entry is laid out otherwise, and a color box that
                        // does not parse leaves the color unknown.
                        b"minf" if video => color = sample_color(file, &inner).ok().flatten(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(picture.filter(|_| video).map(|picture| (picture, color)))
}

/// The longest Dolby Vision configuration record read; it is 24 bytes.
const RECORD: u64 = 64;
/// The most of a codec configuration record read; its parameter sets are a few hundred
/// bytes.
const CONFIG: u64 = 64 << 10;

/// What `minf/stbl/stsd`'s first sample entry says in its `colr`, Dolby Vision and codec
/// configuration boxes.
fn sample_color<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    minf: &BoxHeader,
) -> Result<Option<Color>, String> {
    let Some(stbl) = boxes(file, minf)?.into_iter().find(|b| &b.kind == b"stbl") else {
        return Ok(None);
    };
    let tables = boxes(file, &stbl)?;
    let table = |kind: &[u8; 4]| tables.iter().find(|b| &b.kind == kind);
    let Some(stsd) = table(b"stsd") else {
        return Ok(None);
    };
    // A full box, then the entry count.
    let Some(entry) = next_box(file, stsd.body + 8, stsd.end)? else {
        return Ok(None);
    };
    let mut transfer = None;
    let mut dolby_vision = None;
    let (mut stream, mut units) = match &entry.kind {
        // MPEG-4 part 2, or MPEG-1/2 as its `esds` names them; VC-1. Part 2's rare Studio
        // profile can carry 10 or 12 bits and reads wrong here.
        b"mp4v" | b"vc-1" => (StreamColor::EIGHT_BITS, None),
        b"vp09" => (StreamColor::default(), Some(Units::Vp9)),
        _ => (StreamColor::default(), None),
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
                    .map(|size| Units::Nal(Codec::Hevc, size)),
                Record::H264 => sequence_header::avcc_length_size(&bytes)
                    .map(|size| Units::Nal(Codec::H264, size)),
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
        }
    }
    // A first sample that does not parse says nothing; the headers still read.
    let frame = match (units, table(b"stsz"), table(b"stco").or(table(b"co64"))) {
        (Some(units), Some(sizes), Some(offsets)) => first_sample(file, sizes, offsets)
            .ok()
            .flatten()
            .and_then(|(at, size)| first_frame::read(file, at, at.saturating_add(size), units).ok())
            .unwrap_or_default(),
        _ => FirstFrame::default(),
    };
    Ok(color(
        transfer,
        dolby_vision.as_deref(),
        stream.or(frame.stream),
        frame.color,
    ))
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
