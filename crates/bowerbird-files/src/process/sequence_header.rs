//! What a video stream's sequence header states: the picture size (MPEG-1/2, VC-1, H.264,
//! HEVC) and the color facts (H.264, HEVC, AV1). The units come from an Annex B stream
//! (MPEG-TS) or from a configuration record (Matroska's CodecPrivate, MP4's `hvcC`).

use bowerbird_core::plugin::Picture;

use crate::process::color::StreamColor;

/// The bitstream syntax a sequence header is read in; a PMT's stream type names one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Syntax {
    Mpeg2,
    Vc1,
    H264,
    Hevc,
}

/// A configuration record a container carries for its video track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Record {
    /// `HEVCDecoderConfigurationRecord`: MP4's `hvcC`, Matroska's `V_MPEGH/ISO/HEVC`.
    Hevc,
    /// `AVCDecoderConfigurationRecord`: MP4's `avcC`, Matroska's `V_MPEG4/ISO/AVC`.
    H264,
    /// `AV1CodecConfigurationRecord`: MP4's `av1C`, Matroska's `V_AV1`.
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SequenceHeader {
    pub picture: Picture,
    pub color: StreamColor,
    /// Frames in 1000 seconds: MPEG-1/2's code, H.264's and HEVC's VUI timing.
    pub frame_rate: Option<u32>,
}

/// Larger is a corrupt header, not a picture.
const MAX_SIDE: u32 = 16_384;

/// The first sequence header among `units`, each a NAL unit (or MPEG-2/VC-1 start-code
/// unit) without its start code or length.
pub(crate) fn first<'a>(
    syntax: Syntax,
    units: impl IntoIterator<Item = &'a [u8]>,
) -> Option<SequenceHeader> {
    let units = units.into_iter();
    let header = match syntax {
        Syntax::Mpeg2 => units
            .filter(|unit| unit.first() == Some(&0xB3))
            .find_map(|unit| mpeg2(unit.get(1..)?)),
        Syntax::Vc1 => units
            .filter(|unit| unit.first() == Some(&0x0F))
            .find_map(|unit| vc1(unit.get(1..)?)),
        Syntax::H264 => units
            .filter(|unit| unit.first().is_some_and(|b| b & 0x1F == 7))
            .find_map(|unit| h264(&unescape(unit.get(1..)?))),
        Syntax::Hevc => units
            .filter(|unit| unit.first().is_some_and(|b| (b >> 1) & 0x3F == 33))
            .find_map(|unit| hevc(&unescape(unit.get(2..)?))),
    }?;
    let fits = |side: u32| (1..=MAX_SIDE).contains(&side);
    (fits(header.picture.width) && fits(header.picture.height)).then_some(header)
}

/// What a configuration record's sequence header states of color; nothing when it does not
/// parse.
pub(crate) fn record_color(record: Record, bytes: &[u8]) -> StreamColor {
    let header = match record {
        Record::Hevc => first(Syntax::Hevc, hvcc_units(bytes)),
        Record::H264 => first(Syntax::H264, avcc_units(bytes)),
        Record::Av1 => return av1(bytes),
    };
    header.map(|header| header.color).unwrap_or_default()
}

/// The units of an Annex B stream: what follows each `00 00 01`, up to the next one.
pub(crate) fn annex_b(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = stream;
    std::iter::from_fn(move || {
        let at = find_start(rest)?;
        let unit = rest.get(at + 3..)?;
        let end = find_start(unit).unwrap_or(unit.len());
        rest = unit;
        unit.get(..end)
    })
}

fn find_start(data: &[u8]) -> Option<usize> {
    data.windows(3).position(|w| w == [0, 0, 1])
}

/// Each NAL unit of an `hvcC` record's arrays, cut short where the record ends.
fn hvcc_units(record: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let Some(&arrays) = record.get(22) else {
        return units;
    };
    let mut rest = record.get(23..).unwrap_or_default();
    for _ in 0..arrays {
        // The array's NAL unit type, then its count.
        let Some(count) = be16(rest, 1) else {
            break;
        };
        rest = rest.get(3..).unwrap_or_default();
        for _ in 0..count {
            let Some(unit) = length_prefixed(&mut rest) else {
                return units;
            };
            units.push(unit);
        }
    }
    units
}

/// The bytes of each unit's length in the frames of a track with this `hvcC` record.
pub(crate) fn hvcc_length_size(record: &[u8]) -> Option<u64> {
    record.get(21).map(|byte| u64::from(byte & 3) + 1)
}

/// The same for an `avcC` record.
pub(crate) fn avcc_length_size(record: &[u8]) -> Option<u64> {
    record.get(4).map(|byte| u64::from(byte & 3) + 1)
}

/// The sequence parameter sets of an `avcC` record.
fn avcc_units(record: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let Some(count) = record.get(5).map(|b| b & 0x1F) else {
        return units;
    };
    let mut rest = record.get(6..).unwrap_or_default();
    for _ in 0..count {
        let Some(unit) = length_prefixed(&mut rest) else {
            break;
        };
        units.push(unit);
    }
    units
}

/// A unit after its two-byte length, advancing `rest` past it.
fn length_prefixed<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
    let length = usize::from(be16(rest, 0)?);
    let unit = rest.get(2..2 + length)?;
    *rest = rest.get(2 + length..).unwrap_or_default();
    Some(unit)
}

fn be16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

/// Drops the emulation-prevention `03` of each `00 00 03`.
pub(crate) fn unescape(unit: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(unit.len());
    let mut zeros = 0;
    for &byte in unit {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        zeros = if byte == 0 { zeros + 1 } else { 0 };
        out.push(byte);
    }
    out
}

/// MPEG-1/2 and VC-1 state no transfer here, and carry 8 bits.
fn picture_only(picture: Picture) -> SequenceHeader {
    SequenceHeader {
        picture,
        color: StreamColor::EIGHT_BITS,
        frame_rate: None,
    }
}

/// Its sequence extension's rate factor, almost always 1, is not read.
fn mpeg2(header: &[u8]) -> Option<SequenceHeader> {
    let mut bits = Bits::new(header);
    let picture = Picture {
        width: bits.read(12)?,
        height: bits.read(12)?,
    };
    let code = bits.skip(4).and_then(|()| bits.read(4));
    let frame_rate = match code.unwrap_or(0) {
        1 => Some(23_976),
        2 => Some(24_000),
        3 => Some(25_000),
        4 => Some(29_970),
        5 => Some(30_000),
        6 => Some(50_000),
        7 => Some(59_940),
        8 => Some(60_000),
        _ => None,
    };
    Some(SequenceHeader {
        frame_rate,
        ..picture_only(picture)
    })
}

/// Advanced profile only: Simple and Main carry no sequence header in a stream.
fn vc1(header: &[u8]) -> Option<SequenceHeader> {
    let mut bits = Bits::new(header);
    if bits.read(2)? != 3 {
        return None;
    }
    bits.skip(3 + 2 + 3 + 5 + 1)?;
    Some(picture_only(Picture {
        width: (bits.read(12)? + 1) * 2,
        height: (bits.read(12)? + 1) * 2,
    }))
}

/// `bit_depth_luma_minus8` as bits per sample.
fn bit_depth(bits: &mut Bits<'_>) -> Option<u8> {
    u8::try_from(bits.ue()?.checked_add(8)?).ok()
}

fn h264(sps: &[u8]) -> Option<SequenceHeader> {
    let mut bits = Bits::new(sps);
    let profile = bits.read(8)?;
    bits.skip(16)?;
    bits.ue()?;
    let mut chroma = 1;
    let mut separate_planes = false;
    // The profiles below High state no bit depth: theirs is 8.
    let mut depth = Some(8);
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma = bits.ue()?;
        if chroma == 3 {
            separate_planes = bits.flag()?;
        }
        depth = bit_depth(&mut bits);
        bits.ue()?;
        bits.skip(1)?;
        if bits.flag()? {
            let lists = if chroma == 3 { 12 } else { 8 };
            for list in 0..lists {
                if bits.flag()? {
                    scaling_list(&mut bits, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    bits.ue()?;
    match bits.ue()? {
        0 => {
            bits.ue()?;
        }
        1 => {
            bits.skip(1)?;
            bits.se()?;
            bits.se()?;
            let cycle = bits.ue()?;
            if cycle > 255 {
                return None;
            }
            for _ in 0..cycle {
                bits.se()?;
            }
        }
        _ => {}
    }
    bits.ue()?;
    bits.skip(1)?;
    let width_mbs = bits.ue()?.checked_add(1)?;
    let height_units = bits.ue()?.checked_add(1)?;
    let frame_mbs_only = u32::from(bits.flag()?);
    if frame_mbs_only == 0 {
        bits.skip(1)?;
    }
    bits.skip(1)?;
    let mut width = width_mbs.checked_mul(16)?;
    let mut height = height_units
        .checked_mul(16)?
        .checked_mul(2 - frame_mbs_only)?;
    if bits.flag()? {
        let (unit_x, unit_y) = match (separate_planes, chroma) {
            (true, _) | (false, 0) => (1, 2 - frame_mbs_only),
            (false, 1) => (2, 2 * (2 - frame_mbs_only)),
            (false, 2) => (2, 2 - frame_mbs_only),
            _ => (1, 2 - frame_mbs_only),
        };
        let (left, right, top, bottom) = (bits.ue()?, bits.ue()?, bits.ue()?, bits.ue()?);
        width = width.checked_sub(left.checked_add(right)?.checked_mul(unit_x)?)?;
        height = height.checked_sub(top.checked_add(bottom)?.checked_mul(unit_y)?)?;
    }
    let vui = vui(&mut bits, Syntax::H264);
    Some(SequenceHeader {
        picture: Picture { width, height },
        frame_rate: vui.and_then(|vui| vui.frame_rate),
        color: StreamColor {
            transfer: vui.and_then(|vui| vui.transfer),
            bits: depth,
            read: vui.is_some(),
        },
    })
}

fn scaling_list(bits: &mut Bits<'_>, size: usize) -> Option<()> {
    let (mut last, mut next) = (8i64, 8i64);
    for _ in 0..size {
        if next != 0 {
            // i64: a crafted SPS's delta near i32::MAX would overflow i32.
            next = (last + i64::from(bits.se()?) + 256).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

fn hevc(sps: &[u8]) -> Option<SequenceHeader> {
    let mut bits = Bits::new(sps);
    bits.skip(4)?;
    let sub_layers = usize::try_from(bits.read(3)?).ok()?;
    bits.skip(1)?;
    // profile_tier_level: the general profile and level, then each sub-layer's.
    bits.skip(88 + 8)?;
    let mut present = Vec::with_capacity(sub_layers);
    for _ in 0..sub_layers {
        present.push((bits.flag()?, bits.flag()?));
    }
    if sub_layers > 0 {
        bits.skip(2 * (8 - sub_layers))?;
    }
    for (profile, level) in present {
        let profile_bits = if profile { 88 } else { 0 };
        let level_bits = if level { 8 } else { 0 };
        bits.skip(profile_bits + level_bits)?;
    }
    bits.ue()?;
    let chroma = bits.ue()?;
    let separate_planes = chroma == 3 && bits.flag()?;
    let mut width = bits.ue()?;
    let mut height = bits.ue()?;
    if bits.flag()? {
        let (unit_x, unit_y) = match (separate_planes, chroma) {
            (false, 1) => (2, 2),
            (false, 2) => (2, 1),
            _ => (1, 1),
        };
        let (left, right, top, bottom) = (bits.ue()?, bits.ue()?, bits.ue()?, bits.ue()?);
        width = width.checked_sub(left.checked_add(right)?.checked_mul(unit_x)?)?;
        height = height.checked_sub(top.checked_add(bottom)?.checked_mul(unit_y)?)?;
    }
    let depth = bit_depth(&mut bits);
    let vui = depth.and_then(|_| hevc_vui(&mut bits, sub_layers));
    Some(SequenceHeader {
        picture: Picture { width, height },
        frame_rate: vui.and_then(|vui| vui.frame_rate),
        color: StreamColor {
            transfer: vui.and_then(|vui| vui.transfer),
            bits: depth,
            read: vui.is_some(),
        },
    })
}

/// Most short-term reference sets an SPS may hold, and pictures in one.
const SHORT_TERM_SETS: u32 = 64;
const PICTURES_IN_SET: u32 = 16;

/// The VUI, read past the SPS fields between the bit depth and it.
fn hevc_vui(bits: &mut Bits<'_>, sub_layers: usize) -> Option<Vui> {
    bits.ue()?;
    let order_count_bits = bits.ue()?.checked_add(4).filter(|&n| n <= 16)?;
    let orderings = if bits.flag()? { sub_layers + 1 } else { 1 };
    for _ in 0..orderings * 3 {
        bits.ue()?;
    }
    // Coding and transform block sizes, transform hierarchy depths.
    for _ in 0..6 {
        bits.ue()?;
    }
    if bits.flag()? && bits.flag()? {
        hevc_scaling_lists(bits)?;
    }
    bits.skip(2)?;
    if bits.flag()? {
        bits.skip(8)?;
        bits.ue()?;
        bits.ue()?;
        bits.skip(1)?;
    }
    let sets = bits.ue()?;
    if sets > SHORT_TERM_SETS {
        return None;
    }
    // Each set's picture count: a predicted set reads a flag or two per picture of the one
    // before it, plus one.
    let mut pictures: Vec<u32> = Vec::new();
    for index in 0..sets {
        let count = if index > 0 && bits.flag()? {
            bits.skip(1)?;
            bits.ue()?;
            let mut count = 0;
            for _ in 0..=*pictures.last()? {
                if bits.flag()? || bits.flag()? {
                    count += 1;
                }
            }
            count
        } else {
            let (before, after) = (bits.ue()?, bits.ue()?);
            if before > PICTURES_IN_SET || after > PICTURES_IN_SET {
                return None;
            }
            for _ in 0..before + after {
                bits.ue()?;
                bits.skip(1)?;
            }
            before + after
        };
        pictures.push(count);
    }
    if bits.flag()? {
        let long_term = bits.ue()?;
        if long_term > 32 {
            return None;
        }
        for _ in 0..long_term {
            bits.skip(order_count_bits as usize + 1)?;
        }
    }
    bits.skip(2)?;
    vui(bits, Syntax::Hevc)
}

fn hevc_scaling_lists(bits: &mut Bits<'_>) -> Option<()> {
    for size in 0..4 {
        let matrices = if size == 3 { 2 } else { 6 };
        for _ in 0..matrices {
            if !bits.flag()? {
                bits.ue()?;
                continue;
            }
            if size > 1 {
                bits.se()?;
            }
            for _ in 0..64.min(1 << (4 + 2 * size)) {
                bits.se()?;
            }
        }
    }
    Some(())
}

/// What a VUI states; `None` from [`vui`] when it is cut short before its color.
#[derive(Debug, Clone, Copy, Default)]
struct Vui {
    transfer: Option<u8>,
    frame_rate: Option<u32>,
}

/// `vui_parameters_present_flag`, then the VUI through its timing info, H.264 and HEVC
/// Annex E. A header with no VUI states neither fact.
fn vui(bits: &mut Bits<'_>, syntax: Syntax) -> Option<Vui> {
    if !bits.flag()? {
        return Some(Vui::default());
    }
    if bits.flag()? && bits.read(8)? == 255 {
        bits.skip(32)?;
    }
    if bits.flag()? {
        bits.skip(1)?;
    }
    let mut transfer = None;
    // video_signal_type_present_flag: the format and range, then the color description.
    if bits.flag()? {
        bits.skip(4)?;
        if bits.flag()? {
            bits.skip(8)?;
            transfer = Some(u8::try_from(bits.read(8)?).ok()?);
            bits.skip(8)?;
        }
    }
    Some(Vui {
        transfer,
        frame_rate: vui_frame_rate(bits, syntax),
    })
}

/// The VUI's timing info as frames in 1000 seconds. H.264 counts a tick per field and
/// states whether the rate is fixed; HEVC counts one per picture, and a stream coded as
/// fields states the field rate, so it is not read.
fn vui_frame_rate(bits: &mut Bits<'_>, syntax: Syntax) -> Option<u32> {
    if bits.flag()? {
        bits.ue()?;
        bits.ue()?;
    }
    if syntax == Syntax::Hevc {
        bits.skip(1)?;
        if bits.flag()? {
            return None;
        }
        bits.skip(1)?;
        if bits.flag()? {
            for _ in 0..4 {
                bits.ue()?;
            }
        }
    }
    if !bits.flag()? {
        return None;
    }
    let units = u64::from(bits.read(32)?);
    let scale = u64::from(bits.read(32)?);
    let ticks = match syntax {
        Syntax::H264 if bits.flag()? => units.checked_mul(2)?,
        Syntax::H264 => return None,
        _ => units,
    };
    crate::process::tracks::frame_rate(ticks, scale)
}

/// An `av1C` record: its bits per sample, and the transfer of the sequence header OBU it
/// carries.
fn av1(record: &[u8]) -> StreamColor {
    let (Some(&0x81), Some(&flags)) = (record.first(), record.get(2)) else {
        return StreamColor::default();
    };
    let bits = match (flags & 0x40 != 0, flags & 0x20 != 0) {
        (false, _) => 8,
        (true, false) => 10,
        (true, true) => 12,
    };
    let mut rest = record.get(4..).unwrap_or_default();
    let header = std::iter::from_fn(|| {
        let (kind, header, size) = obu(rest, rest.len())?;
        let payload = rest.get(header..header.checked_add(size)?)?;
        rest = rest.get(header + size..).unwrap_or_default();
        Some((kind, payload))
    })
    .find(|(kind, _)| *kind == AV1_SEQUENCE_HEADER)
    .and_then(|(_, header)| av1_color(header));
    StreamColor {
        bits: Some(bits),
        ..header.unwrap_or_default()
    }
}

pub(crate) const AV1_SEQUENCE_HEADER: u8 = 1;

/// The OBU whose header starts `data`: its type, the length of its header and size, and its
/// payload's size. One with no size runs to `left`, the bytes left of its frame.
pub(crate) fn obu(data: &[u8], left: usize) -> Option<(u8, usize, usize)> {
    let header = *data.first()?;
    let at = 1 + usize::from(header & 0x04 != 0);
    let (size, length) = if header & 0x02 != 0 {
        leb128(data.get(at..)?)?
    } else {
        (left.checked_sub(at)?, 0)
    };
    Some(((header >> 3) & 0x0F, at + length, size))
}

pub(crate) fn leb128(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut value = 0usize;
    for (index, &byte) in bytes.iter().take(8).enumerate() {
        value |= usize::from(byte & 0x7F).checked_shl(7 * index as u32)?;
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

/// `sequence_header_obu` up to `color_config`'s transfer; `None` when it does not parse.
pub(crate) fn av1_color(header: &[u8]) -> Option<StreamColor> {
    let mut bits = Bits::new(header);
    let profile = bits.read(3)?;
    bits.skip(1)?;
    let reduced = bits.flag()?;
    if reduced {
        bits.skip(5)?;
    } else {
        let mut decoder_model = false;
        let mut delay_bits = 0;
        if bits.flag()? {
            bits.skip(64)?;
            if bits.flag()? {
                bits.ue()?;
            }
            decoder_model = bits.flag()?;
            if decoder_model {
                delay_bits = bits.read(5)? as usize + 1;
                bits.skip(32 + 5 + 5)?;
            }
        }
        let initial_delay = bits.flag()?;
        for _ in 0..=bits.read(5)? {
            bits.skip(12)?;
            if bits.read(5)? > 7 {
                bits.skip(1)?;
            }
            if decoder_model && bits.flag()? {
                bits.skip(2 * delay_bits + 1)?;
            }
            if initial_delay && bits.flag()? {
                bits.skip(4)?;
            }
        }
    }
    let width_bits = bits.read(4)? as usize + 1;
    let height_bits = bits.read(4)? as usize + 1;
    bits.skip(width_bits + height_bits)?;
    if !reduced && bits.flag()? {
        bits.skip(7)?;
    }
    bits.skip(3)?;
    if !reduced {
        bits.skip(4)?;
        let order_hint = bits.flag()?;
        if order_hint {
            bits.skip(2)?;
        }
        let screen_content = bits.flag()? || bits.flag()?;
        if screen_content && !bits.flag()? {
            bits.skip(1)?;
        }
        if order_hint {
            bits.skip(3)?;
        }
    }
    bits.skip(3)?;
    // color_config: the bit depth, monochrome, then the color description.
    let depth = match (bits.flag()?, profile) {
        (true, 2) => {
            if bits.flag()? {
                12
            } else {
                10
            }
        }
        (true, _) => 10,
        (false, _) => 8,
    };
    if profile != 1 {
        bits.skip(1)?;
    }
    let transfer = if bits.flag()? {
        bits.skip(8)?;
        Some(u8::try_from(bits.read(8)?).ok()?)
    } else {
        None
    };
    Some(StreamColor {
        transfer,
        bits: Some(depth),
        read: true,
    })
}

/// Reads bits most significant first; `None` past the end.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub(crate) fn flag(&mut self) -> Option<bool> {
        let byte = self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    /// Up to 32 bits.
    pub(crate) fn read(&mut self, count: u32) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..count.min(32) {
            value = (value << 1) | u32::from(self.flag()?);
        }
        Some(value)
    }

    pub(crate) fn skip(&mut self, count: usize) -> Option<()> {
        let at = self.at.checked_add(count)?;
        (at <= self.data.len() * 8).then(|| self.at = at)
    }

    /// Exp-Golomb, unsigned.
    pub(crate) fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.read(zeros)?;
        ((1u64 << zeros) - 1 + u64::from(rest)).try_into().ok()
    }

    pub(crate) fn se(&mut self) -> Option<i32> {
        let code = i64::from(self.ue()?);
        let value = if code % 2 == 1 {
            (code + 1) / 2
        } else {
            -(code / 2)
        };
        value.try_into().ok()
    }
}

/// Builds tiny sequence headers and configuration records for tests.
#[cfg(any(test, feature = "testing"))]
pub mod build {
    /// Writes bits most significant first.
    #[derive(Default)]
    pub struct Writer {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Writer {
        pub fn put(&mut self, count: u32, value: u32) {
            for i in (0..count).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = ((value >> i) & 1) as u8;
                if let Some(last) = self.bytes.last_mut() {
                    *last |= bit << (7 - self.bits % 8);
                }
                self.bits += 1;
            }
        }

        fn ue(&mut self, value: u32) {
            let code = value + 1;
            let length = 32 - code.leading_zeros();
            self.put(length - 1, 0);
            self.put(length, code);
        }

        fn se(&mut self, value: i32) {
            let code = if value > 0 {
                2 * value.unsigned_abs() - 1
            } else {
                2 * value.unsigned_abs()
            };
            self.ue(code);
        }

        /// With the stop bit and emulation-prevention bytes.
        fn finish(mut self) -> Vec<u8> {
            self.put(1, 1);
            escape(&self.bytes)
        }

        /// The bytes as they are, with no stop bit: an OBU's payload.
        pub fn bytes(self) -> Vec<u8> {
            self.bytes
        }
    }

    fn escape(rbsp: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(rbsp.len());
        let mut zeros = 0;
        for &byte in rbsp {
            if zeros >= 2 && byte <= 3 {
                out.push(3);
                zeros = 0;
            }
            zeros = if byte == 0 { zeros + 1 } else { 0 };
            out.push(byte);
        }
        out
    }

    /// The VUI: a sample aspect ratio, the video signal with `transfer` (none when `None`),
    /// then `timing`, each frame's ticks and the ticks a second, as `syntax` counts them.
    fn vui(
        w: &mut Writer,
        transfer: Option<u8>,
        timing: Option<(u32, u32)>,
        syntax: super::Syntax,
    ) {
        w.put(1, 1);
        w.put(1, 1);
        w.put(8, 255);
        w.put(32, 0x0001_0001);
        w.put(1, 0);
        match transfer {
            Some(transfer) => {
                w.put(1, 1);
                w.put(3, 5);
                w.put(1, 0);
                w.put(1, 1);
                w.put(8, 9);
                w.put(8, u32::from(transfer));
                w.put(8, 9);
            }
            None => w.put(1, 0),
        }
        w.put(1, 0);
        if syntax == super::Syntax::Hevc {
            w.put(4, 0);
        }
        match timing {
            Some((ticks, scale)) => {
                w.put(1, 1);
                // H.264 ticks once a field and states its rate fixed.
                if syntax == super::Syntax::H264 {
                    w.put(32, ticks);
                    w.put(32, scale * 2);
                    w.put(1, 1);
                } else {
                    w.put(32, ticks);
                    w.put(32, scale);
                }
            }
            None => w.put(1, 0),
        }
        // The rest of the VUI: HRD, bitstream restriction and the like, all off.
        w.put(8, 0);
    }

    /// An H.264 SPS NAL (with its start code) for `width`x`height`, cropped from whole
    /// macroblocks as encoders do for 1080: High profile, 8 bits, no VUI.
    pub fn h264(width: u32, height: u32) -> Vec<u8> {
        let mut nal = vec![0, 0, 1];
        nal.extend(h264_nal(width, height, None));
        nal
    }

    /// An H.264 High profile SPS NAL of 8 bits, with a VUI stating `transfer`.
    pub fn h264_nal(width: u32, height: u32, transfer: Option<u8>) -> Vec<u8> {
        h264_nal_timed(width, height, transfer, None)
    }

    /// As [`h264_nal`], its VUI's timing stating `timing`, as [`Hevc::timing`]. A VUI is
    /// written when either is stated.
    pub fn h264_nal_timed(
        width: u32,
        height: u32,
        transfer: Option<u8>,
        timing: Option<(u32, u32)>,
    ) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(8, 100);
        w.put(16, 0x0028);
        w.ue(0);
        w.ue(1);
        w.ue(0);
        w.ue(0);
        w.put(1, 0);
        w.put(1, 0);
        w.ue(0);
        w.ue(0);
        w.ue(4);
        w.ue(4);
        w.put(1, 0);
        let (mbs_w, mbs_h) = (width.div_ceil(16), height.div_ceil(16));
        w.ue(mbs_w - 1);
        w.ue(mbs_h - 1);
        w.put(1, 1);
        w.put(1, 1);
        let (crop_x, crop_y) = (mbs_w * 16 - width, mbs_h * 16 - height);
        if crop_x + crop_y > 0 {
            w.put(1, 1);
            w.ue(0);
            w.ue(crop_x / 2);
            w.ue(0);
            w.ue(crop_y / 2);
        } else {
            w.put(1, 0);
        }
        if transfer.is_some() || timing.is_some() {
            vui(&mut w, transfer, timing, super::Syntax::H264);
        } else {
            w.put(1, 0);
        }
        let mut nal = vec![0x67];
        nal.extend(w.finish());
        nal
    }

    /// An HEVC sequence header as encoders write one for a 4K film.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Hevc {
        pub width: u32,
        pub height: u32,
        /// Bits per sample: 10 for Main 10.
        pub bits: u8,
        /// ITU-T H.273 transfer characteristics in the VUI: 1 BT.709, 16 PQ, 18 HLG.
        /// `None` writes no video signal type.
        pub transfer: Option<u8>,
        /// Temporal sub-layers past the first, each with its own profile and level.
        pub sub_layers: u8,
        /// The VUI's timing: each frame's ticks and the ticks a second, as `(1001, 24000)`.
        pub timing: Option<(u32, u32)>,
    }

    impl Hevc {
        /// 4K Main 10 stating PQ.
        pub fn pq() -> Self {
            Self {
                width: 3840,
                height: 2160,
                bits: 10,
                transfer: Some(16),
                sub_layers: 0,
                timing: None,
            }
        }
    }

    /// An HEVC SPS NAL (with its start code) for `width`x`height`, 4:2:0, one sub-layer,
    /// 8 bits and no VUI.
    pub fn hevc(width: u32, height: u32) -> Vec<u8> {
        let mut nal = vec![0, 0, 1];
        nal.extend(hevc_nal(Hevc {
            width,
            height,
            bits: 8,
            transfer: None,
            sub_layers: 0,
            timing: None,
        }));
        nal
    }

    /// An HEVC SPS NAL without a start code. Every SPS field between the picture size and
    /// the VUI is written: scaling lists, PCM, three short-term reference sets (the last
    /// two predicted) and a long-term one.
    pub fn hevc_nal(sps: Hevc) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(4, 0);
        w.put(3, u32::from(sps.sub_layers));
        w.put(1, 1);
        // Main 10, its compatibility flag, progressive, level 5.1.
        w.put(8, 0x02);
        w.put(32, 0x2000_0000);
        w.put(32, 0x8000_0000);
        w.put(16, 0);
        w.put(8, 153);
        for _ in 0..sps.sub_layers {
            w.put(2, 0b11);
        }
        if sps.sub_layers > 0 {
            w.put(2 * (8 - u32::from(sps.sub_layers)), 0);
        }
        for _ in 0..sps.sub_layers {
            w.put(8, 0x02);
            w.put(32, 0x2000_0000);
            w.put(32, 0);
            w.put(16, 0);
            w.put(8, 120);
        }
        w.ue(0);
        w.ue(1);
        w.ue(sps.width);
        w.ue(sps.height);
        w.put(1, 0);
        w.ue(u32::from(sps.bits) - 8);
        w.ue(u32::from(sps.bits) - 8);
        // An 8-bit picture order count.
        w.ue(4);
        w.put(1, 1);
        for _ in 0..=sps.sub_layers {
            w.ue(4);
            w.ue(2);
            w.ue(0);
        }
        for value in [0, 3, 0, 3, 1, 1] {
            w.ue(value);
        }
        // Scaling lists: one predicted, then the rest written out.
        w.put(1, 1);
        w.put(1, 1);
        for size in 0..4 {
            let matrices = if size == 3 { 2 } else { 6 };
            for matrix in 0..matrices {
                if size == 0 && matrix == 0 {
                    w.put(1, 0);
                    w.ue(0);
                    continue;
                }
                w.put(1, 1);
                if size > 1 {
                    w.se(8);
                }
                for coefficient in 0..64.min(1 << (4 + 2 * size)) {
                    w.se(if coefficient % 2 == 0 { 1 } else { -1 });
                }
            }
        }
        // AMP and SAO, then PCM with its depths and sizes.
        w.put(2, 0b11);
        w.put(1, 1);
        w.put(8, 0x77);
        w.ue(0);
        w.ue(1);
        w.put(1, 0);
        w.ue(3);
        // Set 0, never predicted: two pictures before and one after.
        w.ue(2);
        w.ue(1);
        for (delta, used) in [(0, 1), (1, 1), (0, 0)] {
            w.ue(delta);
            w.put(1, used);
        }
        // Set 1, from set 0's three pictures plus one: used, kept, dropped, used.
        w.put(1, 1);
        w.put(1, 0);
        w.ue(0);
        for (used, kept) in [(1, None), (0, Some(1)), (0, Some(0)), (1, None)] {
            w.put(1, used);
            if let Some(kept) = kept {
                w.put(1, kept);
            }
        }
        // Set 2, from set 1's three pictures plus one: all used.
        w.put(1, 1);
        w.put(1, 1);
        w.ue(1);
        for _ in 0..4 {
            w.put(1, 1);
        }
        // One long-term picture: its 8-bit order count and whether it is used.
        w.put(1, 1);
        w.ue(1);
        w.put(8, 0);
        w.put(1, 1);
        // Temporal motion vectors, strong intra smoothing.
        w.put(2, 0b11);
        vui(&mut w, sps.transfer, sps.timing, super::Syntax::Hevc);
        let mut nal = vec![0x42, 0x01];
        nal.extend(w.finish());
        nal
    }

    /// An `hvcC` record holding `sps`.
    pub fn hvcc(sps: Hevc) -> Vec<u8> {
        let nal = hevc_nal(sps);
        let mut record = vec![1, 0x02, 0x20, 0, 0, 0, 0x80, 0, 0, 0, 0, 0, 153];
        record.extend([0xF0, 0, 0xFC, 0xFD]);
        record.extend([0xF8 | (sps.bits - 8), 0xF8 | (sps.bits - 8), 0, 0, 0x0F]);
        // One array: SPS, complete, one unit.
        record.extend([1, 0x80 | 33, 0, 1]);
        record.extend(u16::try_from(nal.len()).unwrap_or(u16::MAX).to_be_bytes());
        record.extend(nal);
        record
    }

    /// An `avcC` record holding one SPS.
    pub fn avcc(width: u32, height: u32, transfer: Option<u8>) -> Vec<u8> {
        let nal = h264_nal(width, height, transfer);
        let mut record = vec![1, 100, 0, 0x28, 0xFF, 0xE1];
        record.extend(u16::try_from(nal.len()).unwrap_or(u16::MAX).to_be_bytes());
        record.extend(nal);
        // No picture parameter set.
        record.push(0);
        record
    }

    /// An `av1C` record of Main profile at `bits` (8 or 10) with a sequence header OBU
    /// stating `transfer`: a timing info and one operating point with a decoder model.
    pub fn av1c(bits: u8, transfer: Option<u8>) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(3, 0);
        w.put(1, 0);
        w.put(1, 0);
        // Timing info with an equal picture interval, and a decoder model of 10-bit delays.
        w.put(1, 1);
        w.put(32, 1001);
        w.put(32, 24_000);
        w.put(1, 1);
        w.ue(0);
        w.put(1, 1);
        w.put(5, 9);
        w.put(32, 1001);
        w.put(10, 0);
        w.put(1, 1);
        w.put(5, 0);
        w.put(12, 0);
        w.put(5, 12);
        w.put(1, 0);
        w.put(1, 1);
        w.put(21, 0);
        w.put(1, 1);
        w.put(4, 9);
        // 12-bit sides of 3840x2160.
        w.put(4, 11);
        w.put(4, 11);
        w.put(12, 3839);
        w.put(12, 2159);
        w.put(1, 0);
        w.put(3, 0b111);
        w.put(4, 0b1111);
        w.put(1, 1);
        w.put(2, 0b11);
        // Screen content tools chosen per frame; integer motion vectors stated, off.
        w.put(1, 1);
        w.put(1, 0);
        w.put(1, 0);
        w.put(3, 6);
        w.put(3, 0b111);
        w.put(1, u32::from(bits > 8));
        w.put(1, 0);
        match transfer {
            Some(transfer) => {
                w.put(1, 1);
                w.put(8, 9);
                w.put(8, u32::from(transfer));
                w.put(8, 9);
            }
            None => w.put(1, 0),
        }
        w.put(1, 0);
        w.put(2, 0);
        w.put(1, 0);
        w.put(1, 1);
        let header = w.bytes();
        let high = if bits > 8 { 0x40 } else { 0 };
        let mut record = vec![0x81, 12, high | 0x0C, 0];
        // A sequence header OBU with its size.
        record.push((1 << 3) | 0x02);
        record.push(u8::try_from(header.len()).unwrap_or(u8::MAX));
        record.extend(header);
        record
    }

    /// An HEVC prefix SEI NAL, without a start code, holding `messages`, each a payload
    /// type and its payload of under 255 bytes.
    pub fn hevc_sei(messages: &[(u8, &[u8])]) -> Vec<u8> {
        let mut rbsp = Vec::new();
        for (kind, payload) in messages {
            rbsp.push(*kind);
            rbsp.push(u8::try_from(payload.len()).unwrap_or(u8::MAX));
            rbsp.extend_from_slice(payload);
        }
        rbsp.push(0x80);
        let mut nal = vec![39 << 1, 1];
        nal.extend(escape(&rbsp));
        nal
    }

    /// The alternative transfer characteristics message stating `transfer`.
    pub fn alternative_transfer(transfer: u8) -> Vec<u8> {
        hevc_sei(&[(147, &[transfer])])
    }

    /// A mastering display message, then HDR10+ dynamic metadata (SMPTE ST 2094-40 in an
    /// ITU-T T.35 message), with zeros that need emulation prevention.
    pub fn hdr10_plus() -> Vec<u8> {
        let mastering = [0u8; 24];
        let metadata = [0xB5, 0, 0x3C, 0, 1, 4, 1, 0, 0, 0, 0x40, 0, 0];
        hevc_sei(&[(137, &mastering), (4, &metadata)])
    }

    /// A Dolby Vision RPU NAL (type 62) as profile 8 writes one: its prefix, then data.
    pub fn dolby_vision_rpu() -> Vec<u8> {
        vec![
            62 << 1,
            1,
            0x19,
            0x08,
            0x09,
            0x00,
            0x00,
            0x03,
            0x00,
            0xA0,
            0x80,
        ]
    }

    /// An IDR slice NAL with `length` bytes of slice data.
    pub fn idr_slice(length: usize) -> Vec<u8> {
        let mut nal = vec![19 << 1, 1, 0xAF];
        nal.resize(3 + length, 0x5A);
        nal
    }

    /// The 23-byte `hvcC` record a muxer writes when the parameter sets ride in the frames:
    /// Main 10, 4-byte unit lengths, no arrays.
    pub fn hvcc_without_arrays() -> Vec<u8> {
        vec![
            1, 0x02, 0x20, 0, 0, 0, 0x90, 0, 0, 0, 0, 0, 120, 0xF0, 0, 0xFC, 0xFD, 0xFA, 0xFA,
            0x18, 0, 0x4F, 0,
        ]
    }

    /// The 7-byte `avcC` record with no parameter sets: High profile, 4-byte unit lengths.
    pub fn avcc_without_sets() -> Vec<u8> {
        vec![1, 100, 0, 0x2A, 0xFF, 0xE0, 0]
    }

    /// An HEVC first frame that carries its own parameter sets, shaped as the measured samples: an access unit
    /// delimiter, VPS, `sps`, PPS, mastering display and light level messages, two slices,
    /// then a suffix SEI.
    pub fn hevc_frame_with_sets(sps: Hevc) -> Vec<Vec<u8>> {
        vec![
            vec![35 << 1, 1, 0x10],
            vec![32 << 1, 1, 0x0C, 0x01, 0xFF, 0xFF, 0x02, 0x20],
            hevc_nal(sps),
            vec![34 << 1, 1, 0xC1, 0x72, 0xB4, 0x62, 0x40],
            hevc_sei(&[(137, &[0x11; 24])]),
            hevc_sei(&[(144, &[0x03, 0xE8, 0x01, 0x90])]),
            idr_slice(120),
            idr_slice(120),
            vec![40 << 1, 1, 0x81, 0x01, 0x80],
        ]
    }

    /// An H.264 SEI NAL holding `messages`, each a payload type and its payload of under 255
    /// bytes.
    pub fn h264_sei(messages: &[(u8, &[u8])]) -> Vec<u8> {
        let mut nal = hevc_sei(messages);
        // HEVC's two-byte header for H.264's one.
        nal.splice(..2, [6]);
        nal
    }

    /// An H.264 first frame that carries its own parameter sets, shaped as the measured samples: `sps` (one of
    /// `h264_nal`'s), a PPS, an encoder's user data message, `extra` SEI and an IDR slice.
    pub fn h264_frame_with_sets(sps: Vec<u8>, extra: Option<Vec<u8>>) -> Vec<Vec<u8>> {
        let mut units = vec![sps, vec![0x68, 0xEE, 0x3C, 0x80]];
        units.push(h264_sei(&[(5, &[0x42; 20])]));
        units.extend(extra);
        let mut idr = vec![0x65, 0x88, 0x84];
        idr.resize(200, 0x5A);
        units.push(idr);
        units
    }

    /// An AV1 OBU of `kind` with its size.
    pub fn av1_obu(kind: u8, payload: &[u8]) -> Vec<u8> {
        // The size is a one-byte leb128.
        assert!(payload.len() < 0x80, "an OBU payload under 128 bytes");
        let mut obu = vec![(kind << 3) | 0x02, payload.len() as u8];
        obu.extend_from_slice(payload);
        obu
    }

    /// The sequence header OBU an `av1c` record carries, with its size.
    pub fn av1_sequence_header(bits: u8, transfer: Option<u8>) -> Vec<u8> {
        av1c(bits, transfer).split_off(4)
    }

    /// A metadata OBU of HDR10+ dynamic metadata (an ITU-T T.35 message).
    pub fn av1_hdr10_plus() -> Vec<u8> {
        av1_obu(5, &[4, 0xB5, 0, 0x3C, 0, 1, 4, 1, 0, 0, 0, 0x40, 0, 0])
    }

    /// An AV1 frame OBU of `length` bytes of data.
    pub fn av1_frame(length: usize) -> Vec<u8> {
        av1_obu(6, &vec![0x5A; length])
    }

    pub fn mpeg2(width: u32, height: u32) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(12, width);
        w.put(12, height);
        w.put(8, 0x13);
        let mut header = vec![0, 0, 1, 0xB3];
        header.extend(w.finish());
        header
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(syntax: Syntax, stream: &[u8]) -> Option<Picture> {
        first(syntax, annex_b(stream)).map(|header| header.picture)
    }

    #[test]
    fn reads_each_codecs_picture_size() {
        let cases = [
            (Syntax::H264, build::h264(1920, 1080), (1920, 1080)),
            (Syntax::H264, build::h264(1280, 720), (1280, 720)),
            (Syntax::Hevc, build::hevc(3840, 2160), (3840, 2160)),
            (Syntax::Mpeg2, build::mpeg2(720, 576), (720, 576)),
        ];
        for (syntax, stream, (width, height)) in cases {
            let mut padded = vec![0, 0, 0, 1, 9, 0xF0];
            padded.extend(stream);
            assert_eq!(
                picture(syntax, &padded),
                Some(Picture { width, height }),
                "{syntax:?} {width}x{height}"
            );
        }
    }

    /// #2409: the transfer and bits per sample past every SPS field before the VUI, through
    /// sub-layers, scaling lists, predicted reference sets and emulation prevention.
    #[test]
    fn reads_the_color_an_hevc_sequence_header_states() {
        use build::Hevc;
        let color = |transfer, bits| StreamColor {
            transfer,
            bits: Some(bits),
            read: true,
        };
        let cases = [
            (Hevc::pq(), color(Some(16), 10)),
            (
                Hevc {
                    transfer: Some(18),
                    sub_layers: 2,
                    ..Hevc::pq()
                },
                color(Some(18), 10),
            ),
            (
                Hevc {
                    transfer: Some(1),
                    bits: 8,
                    width: 1920,
                    height: 1080,
                    ..Hevc::pq()
                },
                color(Some(1), 8),
            ),
            (
                Hevc {
                    transfer: None,
                    ..Hevc::pq()
                },
                color(None, 10),
            ),
        ];
        for (sps, want) in cases {
            let nal = build::hevc_nal(sps);
            assert!(
                nal.windows(3).any(|w| w == [0, 0, 3]),
                "the SPS carries an emulation-prevention byte"
            );
            assert_eq!(
                record_color(Record::Hevc, &build::hvcc(sps)),
                want,
                "{sps:?}"
            );
            let mut stream = vec![0, 0, 0, 1];
            stream.extend(nal);
            let header = first(Syntax::Hevc, annex_b(&stream));
            assert_eq!(header.map(|h| h.color), Some(want), "{sps:?} in a stream");
        }
    }

    #[test]
    fn reads_the_color_of_h264_and_av1_records() {
        assert_eq!(
            record_color(Record::H264, &build::avcc(3840, 2160, Some(1))),
            StreamColor {
                transfer: Some(1),
                bits: Some(8),
                read: true,
            }
        );
        assert_eq!(
            record_color(Record::H264, &build::avcc(3840, 2160, None)),
            StreamColor {
                transfer: None,
                bits: Some(8),
                read: true,
            }
        );
        for (bits, transfer) in [(10, Some(16)), (10, None), (8, Some(1))] {
            assert_eq!(
                record_color(Record::Av1, &build::av1c(bits, transfer)),
                StreamColor {
                    transfer,
                    bits: Some(bits),
                    read: true,
                },
                "{bits} bits, {transfer:?}"
            );
        }
    }

    #[test]
    fn truncated_or_garbled_headers_never_panic() {
        let streams = [
            build::h264(1920, 1080),
            build::hevc(3840, 2160),
            build::hvcc(build::Hevc::pq()),
            build::avcc(1920, 1080, Some(1)),
            build::av1c(10, Some(16)),
        ];
        for stream in streams {
            for end in 0..stream.len() {
                let _ = picture(Syntax::H264, &stream[..end]);
                let _ = picture(Syntax::Hevc, &stream[..end]);
                for record in [Record::Hevc, Record::H264, Record::Av1] {
                    let _ = record_color(record, &stream[..end]);
                }
            }
        }
        assert_eq!(picture(Syntax::H264, &[0, 0, 1, 0x67, 100]), None);
        let garbage: Vec<u8> = (0..4096u32).map(|i| (i * 7919 % 251) as u8).collect();
        for syntax in [Syntax::Mpeg2, Syntax::Vc1, Syntax::H264, Syntax::Hevc] {
            let _ = picture(syntax, &garbage);
        }
        for record in [Record::Hevc, Record::H264, Record::Av1] {
            let _ = record_color(record, &garbage);
        }
        assert_eq!(unescape(&[0, 0, 3, 1, 0, 0, 3]), [0, 0, 1, 0, 0]);
    }
}
