//! What the first frame of a video stream states of HDR beyond its configuration record:
//! the sequence header a stream carries in its frames alone, the alternative transfer
//! characteristics message, HDR10+ dynamic metadata, a Dolby Vision RPU, and VP9's profile.
//! Matroska and MP4 frames are walked unit by unit, reading only the units that can say;
//! slices are seeked over.

use std::io::{Read, Seek};

use crate::process::bounded_file::BoundedFile;
use crate::process::color::StreamColor;
use crate::process::sequence_header::{self, AV1_SEQUENCE_HEADER, Syntax, unescape};

/// What a frame's units state; each empty when none says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameColor {
    /// `preferred_transfer_characteristics`, ITU-T H.273: an HLG stream states 14 in its
    /// sequence header for sets without HLG, and 18 here.
    pub alternative_transfer: Option<u8>,
    pub hdr10_plus: bool,
    /// A Dolby Vision RPU, as muxers that write no configuration record leave it.
    pub dolby_vision: bool,
}

/// What a track's first frame states: its signals, and its own sequence header's color.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FirstFrame {
    pub color: FrameColor,
    pub stream: StreamColor,
}

/// How a track's frames carry their units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Units {
    /// H.264 or HEVC NAL units, each after a big-endian length of this many bytes.
    Nal(Syntax, u64),
    /// AV1 OBUs.
    Av1,
    Vp9,
}

/// The unspecified HEVC type Dolby Vision's RPU takes.
const RPU: u8 = 62;
/// The RPU's first byte after its NAL header.
const RPU_PREFIX: u8 = 0x19;
/// An ITU-T T.35 message's start for HDR10+: the US, Samsung, its oriented code 1 and
/// application 4.
const HDR10_PLUS: [u8; 6] = [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04];
/// AV1's metadata OBU, and its type that carries an ITU-T T.35 message.
const AV1_METADATA: u8 = 5;
const AV1_T35: usize = 4;
/// Most units of a frame looked at: a 4K frame has tens of slices.
const UNITS: usize = 512;
/// The largest unit read; a sequence header, an SEI or an RPU is hundreds of bytes.
const UNIT_MAX: u64 = 64 << 10;
/// The longest OBU header: its two bytes and an 8-byte size.
const OBU_HEADER: u64 = 10;

/// A NAL unit that can state color.
enum Nal {
    SequenceHeader,
    Sei,
    Rpu,
}

/// The kind of NAL unit whose header starts with `first`, and the header's length.
fn nal(syntax: Syntax, first: u8) -> Option<(Nal, usize)> {
    match syntax {
        Syntax::Hevc => match (first >> 1) & 0x3F {
            33 => Some((Nal::SequenceHeader, 2)),
            // Prefix and suffix.
            39 | 40 => Some((Nal::Sei, 2)),
            RPU => Some((Nal::Rpu, 2)),
            _ => None,
        },
        Syntax::H264 => match first & 0x1F {
            7 => Some((Nal::SequenceHeader, 1)),
            6 => Some((Nal::Sei, 1)),
            _ => None,
        },
        Syntax::Mpeg2 | Syntax::Vc1 => None,
    }
}

impl FrameColor {
    /// The signals `units` of a `syntax` stream state, each a NAL unit without its start code
    /// or length.
    pub(crate) fn of<'a>(syntax: Syntax, units: impl IntoIterator<Item = &'a [u8]>) -> Self {
        let mut frame = Self::default();
        for unit in units {
            frame.take(syntax, unit);
        }
        frame
    }

    fn take(&mut self, syntax: Syntax, unit: &[u8]) {
        let Some((kind, header)) = unit.first().and_then(|&first| nal(syntax, first)) else {
            return;
        };
        match kind {
            Nal::Rpu => self.dolby_vision |= unit.get(header) == Some(&RPU_PREFIX),
            Nal::Sei => self.messages(&unescape(unit.get(header..).unwrap_or_default())),
            Nal::SequenceHeader => {}
        }
    }

    fn messages(&mut self, mut rbsp: &[u8]) {
        // The trailing bits start with `80`.
        while rbsp.first().is_some_and(|&byte| byte != 0x80) {
            let (Some(kind), Some(size)) = (number(&mut rbsp), number(&mut rbsp)) else {
                return;
            };
            let Some(payload) = rbsp.get(..size) else {
                return;
            };
            match kind {
                147 => self.alternative_transfer = payload.first().copied(),
                4 => self.hdr10_plus |= payload.starts_with(&HDR10_PLUS),
                _ => {}
            }
            rbsp = rbsp.get(size..).unwrap_or_default();
        }
    }

    /// An AV1 metadata OBU's payload: its type, then the message.
    fn av1_metadata(&mut self, payload: &[u8]) {
        if let Some((AV1_T35, length)) = sequence_header::leb128(payload) {
            let message = payload.get(length..).unwrap_or_default();
            self.hdr10_plus |= message.starts_with(&HDR10_PLUS);
        }
    }
}

/// An SEI message's type or size: a run of `FF`, each 255, plus the byte that ends it.
fn number(rbsp: &mut &[u8]) -> Option<usize> {
    let mut value = 0usize;
    loop {
        let (&byte, rest) = rbsp.split_first()?;
        *rbsp = rest;
        value = value.checked_add(usize::from(byte))?;
        if byte != 0xFF {
            return Some(value);
        }
    }
}

/// What the frame from `at` to `end` states, its units carried as `units` says.
pub(crate) fn read<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    at: u64,
    end: u64,
    units: Units,
) -> Result<FirstFrame, String> {
    let end = end.min(file.len());
    match units {
        Units::Nal(syntax, length_size) => nal_frame(file, at, end, syntax, length_size),
        Units::Av1 => av1_frame(file, at, end),
        Units::Vp9 => vp9_frame(file, at, end),
    }
}

fn nal_frame<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    mut at: u64,
    end: u64,
    syntax: Syntax,
    length_size: u64,
) -> Result<FirstFrame, String> {
    let mut frame = FirstFrame::default();
    let mut header_read = false;
    for _ in 0..UNITS {
        // The length and the NAL header's first byte.
        if at.saturating_add(length_size + 1) > end {
            break;
        }
        let head = file.header(at, length_size + 1)?;
        let length_bytes = usize::try_from(length_size).map_err(|e| e.to_string())?;
        let length = head
            .get(..length_bytes)
            .ok_or("cut short in a unit's length")?
            .iter()
            .fold(0u64, |value, &byte| (value << 8) | u64::from(byte));
        let first = *head
            .get(length_bytes)
            .ok_or("cut short in a unit's header")?;
        let body = at + length_size;
        let Some(unit_end) = body.checked_add(length).filter(|&unit_end| unit_end <= end) else {
            break;
        };
        match nal(syntax, first) {
            Some((Nal::SequenceHeader, _)) if !header_read && length <= UNIT_MAX => {
                let unit = file.read(body, length)?;
                if let Some(header) = sequence_header::first(syntax, [&unit[..]]) {
                    frame.stream = header.color;
                    header_read = true;
                }
            }
            Some((Nal::Sei | Nal::Rpu, _)) if length <= UNIT_MAX => {
                frame.color.take(syntax, &file.read(body, length)?);
            }
            _ => {}
        }
        at = unit_end;
    }
    Ok(frame)
}

fn av1_frame<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    mut at: u64,
    end: u64,
) -> Result<FirstFrame, String> {
    let mut frame = FirstFrame::default();
    for _ in 0..UNITS {
        if at >= end {
            break;
        }
        let left = end - at;
        let head = file.header(at, OBU_HEADER.min(left))?;
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        let Some((kind, header, size)) = sequence_header::obu(&head, left) else {
            break;
        };
        let body = at + header as u64;
        let size = size as u64;
        let Some(obu_end) = body.checked_add(size).filter(|&obu_end| obu_end <= end) else {
            break;
        };
        if size <= UNIT_MAX {
            match kind {
                AV1_SEQUENCE_HEADER => {
                    if let Some(color) = sequence_header::av1_color(&file.read(body, size)?) {
                        frame.stream = color;
                    }
                }
                AV1_METADATA => frame.color.av1_metadata(&file.read(body, size)?),
                _ => {}
            }
        }
        at = obu_end;
    }
    Ok(frame)
}

/// VP9's uncompressed header opens with a frame marker of `10` and the profile, low bit
/// first; profiles 0 and 1 carry 8 bits.
fn vp9_frame<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    at: u64,
    end: u64,
) -> Result<FirstFrame, String> {
    if at >= end {
        return Ok(FirstFrame::default());
    }
    let first = file.read(at, 1)?;
    let eight_bits = first
        .first()
        .is_some_and(|byte| byte >> 6 == 0b10 && byte & 0x10 == 0);
    Ok(FirstFrame {
        stream: if eight_bits {
            StreamColor::EIGHT_BITS
        } else {
            StreamColor::default()
        },
        ..FirstFrame::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::sequence_header::build;

    #[test]
    fn reads_each_signal_of_a_frames_units() {
        let alternative = build::alternative_transfer(18);
        let hdr10_plus = build::hdr10_plus();
        let rpu = build::dolby_vision_rpu();
        let slice = build::idr_slice(40);
        assert_eq!(
            FrameColor::of(Syntax::Hevc, [&alternative[..], &slice]),
            FrameColor {
                alternative_transfer: Some(18),
                ..FrameColor::default()
            }
        );
        assert_eq!(
            FrameColor::of(Syntax::Hevc, [&hdr10_plus[..], &slice, &rpu]),
            FrameColor {
                hdr10_plus: true,
                dolby_vision: true,
                ..FrameColor::default()
            }
        );
        // Closed captions ride in a T.35 message too, under another provider.
        let captions = build::hevc_sei(&[(4, &[0xB5, 0x00, 0x31, 0x47, 0x41, 0x39, 0x34])]);
        assert_eq!(
            FrameColor::of(Syntax::Hevc, [&captions[..], &slice]),
            FrameColor::default()
        );
    }

    #[test]
    fn garbled_units_never_panic() {
        let units = [
            build::alternative_transfer(18),
            build::hdr10_plus(),
            build::dolby_vision_rpu(),
        ];
        for unit in &units {
            for end in 0..unit.len() {
                let _ = FrameColor::of(Syntax::Hevc, [&unit[..end]]);
            }
        }
        let _ = FrameColor::of(Syntax::Hevc, [&[39 << 1, 1, 0xFF, 0xFF, 0xFF][..]]);
    }
}
