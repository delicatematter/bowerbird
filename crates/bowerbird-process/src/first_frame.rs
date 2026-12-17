//! What the first frame of an HEVC stream states of HDR beyond its sequence header: the
//! alternative transfer characteristics message, HDR10+ dynamic metadata and a Dolby Vision
//! RPU. Matroska and MP4 frames are walked unit by unit, reading only the units that can
//! say; slices are seeked over.

use std::io::{Read, Seek};

use crate::bounded_file::BoundedFile;
use crate::sequence_header::unescape;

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

/// Prefix and suffix SEI, and the unspecified type Dolby Vision's RPU takes.
const SEI: [u8; 2] = [39, 40];
const RPU: u8 = 62;
/// The RPU's first byte after its NAL header.
const RPU_PREFIX: u8 = 0x19;
/// An ITU-T T.35 message's start for HDR10+: the US, Samsung, its oriented code 1 and
/// application 4.
const HDR10_PLUS: [u8; 6] = [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04];
/// Most units of a frame looked at: a 4K frame has tens of slices.
const UNITS: usize = 512;
/// The largest SEI or RPU read; theirs are hundreds of bytes.
const UNIT_MAX: u64 = 64 << 10;

impl FrameColor {
    /// The facts `units` state, each a NAL unit without its start code or length.
    pub(crate) fn of<'a>(units: impl IntoIterator<Item = &'a [u8]>) -> Self {
        let mut frame = Self::default();
        for unit in units {
            frame.take(unit);
        }
        frame
    }

    fn take(&mut self, unit: &[u8]) {
        let Some(kind) = unit.first().map(|byte| (byte >> 1) & 0x3F) else {
            return;
        };
        if kind == RPU {
            self.dolby_vision |= unit.get(2) == Some(&RPU_PREFIX);
        } else if SEI.contains(&kind) {
            self.messages(&unescape(unit.get(2..).unwrap_or_default()));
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

/// The facts of the frame from `at` to `end`, whose units each follow a big-endian length of
/// `length_size` bytes.
pub(crate) fn read<R: Read + Seek>(
    file: &mut BoundedFile<R>,
    mut at: u64,
    end: u64,
    length_size: u64,
) -> Result<FrameColor, String> {
    let end = end.min(file.len());
    let mut frame = FrameColor::default();
    for _ in 0..UNITS {
        // The length and the two-byte NAL header.
        if at.saturating_add(length_size + 2) > end {
            break;
        }
        let head = file.header(at, length_size + 2)?;
        let length_bytes = usize::try_from(length_size).map_err(|e| e.to_string())?;
        let length = head
            .get(..length_bytes)
            .ok_or("cut short in a unit's length")?
            .iter()
            .fold(0u64, |value, &byte| (value << 8) | u64::from(byte));
        let kind = (head
            .get(length_bytes)
            .ok_or("cut short in a unit's header")?
            >> 1)
            & 0x3F;
        let body = at + length_size;
        let Some(unit_end) = body.checked_add(length).filter(|&unit_end| unit_end <= end) else {
            break;
        };
        if (kind == RPU || SEI.contains(&kind)) && length <= UNIT_MAX {
            frame.take(&file.read(body, length)?);
        }
        at = unit_end;
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sequence_header::build;

    #[test]
    fn reads_each_signal_of_a_frames_units() {
        let alternative = build::alternative_transfer(18);
        let hdr10_plus = build::hdr10_plus();
        let rpu = build::dolby_vision_rpu();
        let slice = build::idr_slice(40);
        assert_eq!(
            FrameColor::of([&alternative[..], &slice]),
            FrameColor {
                alternative_transfer: Some(18),
                ..FrameColor::default()
            }
        );
        assert_eq!(
            FrameColor::of([&hdr10_plus[..], &slice, &rpu]),
            FrameColor {
                hdr10_plus: true,
                dolby_vision: true,
                ..FrameColor::default()
            }
        );
        // Closed captions ride in a T.35 message too, under another provider.
        let captions = build::hevc_sei(&[(4, &[0xB5, 0x00, 0x31, 0x47, 0x41, 0x39, 0x34])]);
        assert_eq!(
            FrameColor::of([&captions[..], &slice]),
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
                let _ = FrameColor::of([&unit[..end]]);
            }
        }
        let _ = FrameColor::of([&[39 << 1, 1, 0xFF, 0xFF, 0xFF][..]]);
    }
}
