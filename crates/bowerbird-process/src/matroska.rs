//! Matroska and WebM: Info's duration and title, the first video track's picture size and
//! color (its Colour, Dolby Vision mapping and CodecPrivate's sequence header), and the
//! Segment's tags. Only Info, Tracks, Tags and SeekHead are read, each by a fixed number of
//! levels; everything else (Clusters, Chapters, Attachments) is skipped by seeking.

use std::io::{Read, Seek};
use std::time::Duration;

use bowerbird_core::plugin::{Color, Container, Picture};

use crate::bounded_file::BoundedFile;
use crate::color::{DOLBY_VISION, color};
use crate::header_reader::{non_empty, year};
use crate::sequence_header::{self, Record};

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
const BLOCK_ADDITION_MAPPING: u32 = 0x41E4;
const BLOCK_ADD_ID_TYPE: u32 = 0x41E7;
const BLOCK_ADD_ID_EXTRA_DATA: u32 = 0x41ED;
const TAGS: u32 = 0x1254_C367;
const TAG: u32 = 0x7373;
const SIMPLE_TAG: u32 = 0x67C8;
const TAG_NAME: u32 = 0x45A3;
const TAG_STRING: u32 = 0x4487;
const CLUSTER: u32 = 0x1F43_B675;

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
    while at < segment_end {
        let Some(element) = element_at(file, at)? else {
            break;
        };
        if element.id == CLUSTER {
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
    if let Some(tracks) = bodies.tracks
        && let Some((picture, color)) = video(&tracks)?
    {
        container.picture = Some(picture);
        container.color = color;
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

/// The picture size and color of the first track with video settings.
fn video(tracks: &[u8]) -> Result<Option<(Picture, Option<Color>)>, String> {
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
        for (id, value) in children(video)? {
            let pixels = || uint(value).map_or(0, |n| u32::try_from(n).unwrap_or(u32::MAX));
            match id {
                PIXEL_WIDTH => picture.width = pixels(),
                PIXEL_HEIGHT => picture.height = pixels(),
                COLOUR => {
                    // A malformed Colour is no color, as in MP4: the file still reads.
                    transfer = children(value)
                        .unwrap_or_default()
                        .into_iter()
                        .find(|(id, _)| *id == TRANSFER_CHARACTERISTICS)
                        .and_then(|(_, value)| uint(value));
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
        let record = match field(CODEC_ID).map(text).as_deref() {
            Some("V_MPEGH/ISO/HEVC") => Some(Record::Hevc),
            Some("V_MPEG4/ISO/AVC") => Some(Record::H264),
            Some("V_AV1") => Some(Record::Av1),
            _ => None,
        };
        let stream = record
            .zip(field(CODEC_PRIVATE))
            .map(|(record, bytes)| sequence_header::record_color(record, bytes))
            .unwrap_or_default();
        return Ok(Some((picture, color(transfer, dolby_vision, stream))));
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
            container.ids.tmdb_id = id.parse().ok();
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
