//! The picture size from a video stream's sequence header: MPEG-1/2, VC-1, H.264, HEVC.

use bowerbird_core::plugin::Picture;

/// The codecs whose sequence header is read; a PMT's stream type names one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    Mpeg2,
    Vc1,
    H264,
    Hevc,
}

/// Larger is a corrupt header, not a picture.
const MAX_SIDE: u32 = 16_384;

/// The first sequence header's picture size in `stream`, an elementary stream.
pub(crate) fn picture(codec: Codec, stream: &[u8]) -> Option<Picture> {
    let units = start_codes(stream);
    let picture = match codec {
        Codec::Mpeg2 => units
            .filter(|unit| unit.first() == Some(&0xB3))
            .find_map(|unit| mpeg2(unit.get(1..)?)),
        Codec::Vc1 => units
            .filter(|unit| unit.first() == Some(&0x0F))
            .find_map(|unit| vc1(unit.get(1..)?)),
        Codec::H264 => units
            .filter(|unit| unit.first().is_some_and(|b| b & 0x1F == 7))
            .find_map(|unit| h264(&unescape(unit.get(1..)?))),
        Codec::Hevc => units
            .filter(|unit| unit.first().is_some_and(|b| (b >> 1) & 0x3F == 33))
            .find_map(|unit| hevc(&unescape(unit.get(2..)?))),
    }?;
    let fits = |side: u32| (1..=MAX_SIDE).contains(&side);
    (fits(picture.width) && fits(picture.height)).then_some(picture)
}

/// What follows each `00 00 01`, up to the next one.
fn start_codes(stream: &[u8]) -> impl Iterator<Item = &[u8]> {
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

/// Drops the emulation-prevention `03` of each `00 00 03`.
fn unescape(unit: &[u8]) -> Vec<u8> {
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

fn mpeg2(header: &[u8]) -> Option<Picture> {
    let mut bits = Bits::new(header);
    Some(Picture {
        width: bits.read(12)?,
        height: bits.read(12)?,
    })
}

/// Advanced profile only: Simple and Main carry no sequence header in a stream.
fn vc1(header: &[u8]) -> Option<Picture> {
    let mut bits = Bits::new(header);
    if bits.read(2)? != 3 {
        return None;
    }
    bits.skip(3 + 2 + 3 + 5 + 1)?;
    Some(Picture {
        width: (bits.read(12)? + 1) * 2,
        height: (bits.read(12)? + 1) * 2,
    })
}

fn h264(sps: &[u8]) -> Option<Picture> {
    let mut bits = Bits::new(sps);
    let profile = bits.read(8)?;
    bits.skip(16)?;
    bits.ue()?;
    let mut chroma = 1;
    let mut separate_planes = false;
    if matches!(
        profile,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135
    ) {
        chroma = bits.ue()?;
        if chroma == 3 {
            separate_planes = bits.flag()?;
        }
        bits.ue()?;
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
            for _ in 0..bits.ue()?.min(255) {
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
    Some(Picture { width, height })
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

fn hevc(sps: &[u8]) -> Option<Picture> {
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
    Some(Picture { width, height })
}

/// Reads bits most significant first; `None` past the end.
struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    fn flag(&mut self) -> Option<bool> {
        let byte = self.data.get(self.at / 8)?;
        let bit = (byte >> (7 - self.at % 8)) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    /// Up to 32 bits.
    fn read(&mut self, count: u32) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..count.min(32) {
            value = (value << 1) | u32::from(self.flag()?);
        }
        Some(value)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        let at = self.at.checked_add(count)?;
        (at <= self.data.len() * 8).then(|| self.at = at)
    }

    /// Exp-Golomb, unsigned.
    fn ue(&mut self) -> Option<u32> {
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

    fn se(&mut self) -> Option<i32> {
        let code = i64::from(self.ue()?);
        let value = if code % 2 == 1 {
            (code + 1) / 2
        } else {
            -(code / 2)
        };
        value.try_into().ok()
    }
}

/// Builds tiny sequence headers for tests.
#[cfg(test)]
pub(crate) mod build {
    /// Writes bits most significant first.
    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        bits: usize,
    }

    impl Writer {
        fn put(&mut self, count: u32, value: u32) {
            for i in (0..count).rev() {
                if self.bits.is_multiple_of(8) {
                    self.bytes.push(0);
                }
                let bit = ((value >> i) & 1) as u8;
                *self.bytes.last_mut().unwrap() |= bit << (7 - self.bits % 8);
                self.bits += 1;
            }
        }

        fn ue(&mut self, value: u32) {
            let code = value + 1;
            let length = 32 - code.leading_zeros();
            self.put(length - 1, 0);
            self.put(length, code);
        }

        fn finish(mut self) -> Vec<u8> {
            self.put(1, 1);
            self.bytes
        }
    }

    /// An H.264 High profile SPS NAL (with its start code) for `width`x`height`,
    /// cropped from whole macroblocks as encoders do for 1080.
    pub(crate) fn h264(width: u32, height: u32) -> Vec<u8> {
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
        w.put(1, 0);
        let mut nal = vec![0, 0, 1, 0x67];
        nal.extend(w.finish());
        nal
    }

    /// An HEVC SPS NAL for `width`x`height`, 4:2:0, one sub-layer.
    pub(crate) fn hevc(width: u32, height: u32) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(4, 0);
        w.put(3, 0);
        w.put(1, 1);
        w.put(8, 0x01);
        w.put(32, 0x6000_0000);
        w.put(32, 0);
        w.put(16, 0);
        w.put(8, 120);
        w.ue(0);
        w.ue(1);
        w.ue(width);
        w.ue(height);
        w.put(1, 0);
        let mut nal = vec![0, 0, 1, 0x42, 0x01];
        nal.extend(w.finish());
        nal
    }

    pub(crate) fn mpeg2(width: u32, height: u32) -> Vec<u8> {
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

    #[test]
    fn reads_each_codecs_picture_size() {
        let cases = [
            (Codec::H264, build::h264(1920, 1080), (1920, 1080)),
            (Codec::H264, build::h264(1280, 720), (1280, 720)),
            (Codec::Hevc, build::hevc(3840, 2160), (3840, 2160)),
            (Codec::Mpeg2, build::mpeg2(720, 576), (720, 576)),
        ];
        for (codec, stream, (width, height)) in cases {
            let mut padded = vec![0, 0, 0, 1, 9, 0xF0];
            padded.extend(stream);
            assert_eq!(
                picture(codec, &padded),
                Some(Picture { width, height }),
                "{codec:?} {width}x{height}"
            );
        }
    }

    #[test]
    fn truncated_or_garbled_headers_never_panic() {
        for stream in [build::h264(1920, 1080), build::hevc(3840, 2160)] {
            for end in 0..stream.len() {
                let _ = picture(Codec::H264, &stream[..end]);
                let _ = picture(Codec::Hevc, &stream[..end]);
            }
        }
        assert_eq!(picture(Codec::H264, &[0, 0, 1, 0x67, 100]), None);
        let garbage: Vec<u8> = (0..4096u32).map(|i| (i * 7919 % 251) as u8).collect();
        for codec in [Codec::Mpeg2, Codec::Vc1, Codec::H264, Codec::Hevc] {
            let _ = picture(codec, &garbage);
        }
        assert_eq!(unescape(&[0, 0, 3, 1, 0, 0, 3]), [0, 0, 1, 0, 0]);
    }
}
