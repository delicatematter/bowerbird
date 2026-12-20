//! What an audio track's first frames state that no container does: AC-3 and E-AC-3's
//! channels and Atmos (ETSI TS 102 366), DTS's kind and channels from its core and
//! extension substream (ETSI TS 102 114), and TrueHD's channels and Atmos from its major
//! sync. One reading per format, whatever container carries it.

use bowerbird_core::Audio;
use bowerbird_core::plugin::AudioTrack;

use crate::process::sequence_header::Bits;

/// The most of a track's first frames read: a DTS-HD MA frame runs to tens of KiB.
pub(crate) const HEAD: u64 = 64 << 10;
/// Most AC-3 or E-AC-3 frames walked for the substreams of the first program.
const FRAMES: usize = 16;

/// What the first frames state; each `None` when they do not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AudioFrame {
    /// A DTS kind only the frames tell apart.
    pub codec: Option<Audio>,
    pub channels: Option<u8>,
    pub atmos: Option<bool>,
}

impl AudioFrame {
    /// `track` with what the frames state over what its container does.
    pub fn over(self, track: AudioTrack) -> AudioTrack {
        AudioTrack {
            codec: self.codec.or(track.codec),
            channels: self.channels.or(track.channels),
            atmos: self.atmos.or(track.atmos),
            ..track
        }
    }
}

/// Whether a track of `codec` has facts in its frames.
pub(crate) fn wanted(codec: Option<Audio>) -> bool {
    reader(codec).is_some()
}

/// What `data`, a track's bytes from its first frame on, states for a track of `codec`.
pub(crate) fn read(codec: Option<Audio>, data: &[u8]) -> AudioFrame {
    let data = data.get(..HEAD as usize).unwrap_or(data);
    reader(codec).map_or_else(AudioFrame::default, |reader| reader(data))
}

fn reader(codec: Option<Audio>) -> Option<fn(&[u8]) -> AudioFrame> {
    use Audio as A;
    match codec? {
        A::Ac3 | A::Eac3 => Some(dolby_digital),
        A::Dts | A::DtsHd | A::DtsHdMa | A::DtsHdHra | A::DtsExpress | A::DtsX => Some(dts),
        A::TrueHd => Some(truehd),
        _ => None,
    }
}

/// Channel locations, as E-AC-3's `chanmap` numbers them (Table E.1.4), bit `n` for
/// location `n`: L, C, R, Ls, Rs, Lc/Rc, Lrs/Rrs, Cs, Ts, Lsd/Rsd, Lw/Rw, Lvh/Rvh, Cvh,
/// Lts/Rts, LFE2, LFE.
const PAIRS: u16 = 1 << 5 | 1 << 6 | 1 << 9 | 1 << 10 | 1 << 11 | 1 << 13;
const LFE: u16 = 1 << 15;

fn located_channels(locations: u16) -> u8 {
    (0..16)
        .filter(|bit| locations & (1 << bit) != 0)
        .map(|bit| if PAIRS & (1 << bit) != 0 { 2 } else { 1 })
        .sum()
}

/// The locations of `acmod`: dual mono reads as L and R, a lone surround as Cs.
fn acmod_locations(acmod: u32, lfe: bool) -> u16 {
    const L: u16 = 1;
    const C: u16 = 1 << 1;
    const R: u16 = 1 << 2;
    const LS: u16 = 1 << 3;
    const RS: u16 = 1 << 4;
    const CS: u16 = 1 << 7;
    let fronts = match acmod {
        1 => C,
        0 | 2 | 4 | 6 => L | R,
        _ => L | C | R,
    };
    let surround = match acmod {
        4 | 5 => CS,
        6 | 7 => LS | RS,
        _ => 0,
    };
    fronts | surround | if lfe { LFE } else { 0 }
}

const AC3_SYNC: [u8; 2] = [0x0B, 0x77];

/// One AC-3 or E-AC-3 frame's header.
struct DolbyFrame {
    size: usize,
    /// Independent (or an AC-3 frame), else dependent on the one before.
    independent: bool,
    substream: u32,
    locations: u16,
    /// E-AC-3's JOC flag; `None` for AC-3 or a header cut short before it.
    atmos: Option<bool>,
    /// An E-AC-3 header that ran out before its JOC flag.
    cut: bool,
}

/// The first program, its independent substream with the dependent ones after it: their
/// channels, and Atmos where any substream's JOC flag states it. A unit not read to its
/// end states no Atmos.
fn dolby_digital(data: &[u8]) -> AudioFrame {
    let Some(mut at) = (0..data.len().saturating_sub(6)).find(|&at| {
        data.get(at..)
            .is_some_and(|frame| frame.starts_with(&AC3_SYNC) && dolby_frame(frame).is_some())
    }) else {
        return AudioFrame::default();
    };
    let mut locations = 0;
    let mut atmos = None;
    let mut cut = false;
    let mut program = false;
    let mut whole = false;
    for _ in 0..FRAMES {
        let Some(frame) = data.get(at..).filter(|frame| frame.starts_with(&AC3_SYNC)) else {
            whole = true;
            break;
        };
        let Some(header) = dolby_frame(frame) else {
            break;
        };
        if header.independent {
            if program || header.substream != 0 {
                whole = true;
                break;
            }
            program = true;
        }
        if program {
            locations |= header.locations;
            // None < false < true: any substream's set flag wins.
            atmos = atmos.max(header.atmos);
            cut |= header.cut;
        }
        if header.size > frame.len() {
            break;
        }
        at += header.size;
    }
    let atmos = match atmos {
        Some(false) if cut => None,
        atmos => atmos.filter(|_| whole),
    };
    AudioFrame {
        codec: None,
        channels: program.then(|| located_channels(locations)),
        atmos,
    }
}

fn dolby_frame(frame: &[u8]) -> Option<DolbyFrame> {
    match frame.get(5)? >> 3 {
        0..=8 => ac3_frame(frame),
        11..=16 => eac3_frame(frame),
        _ => None,
    }
}

/// Kbit/s by `frmsizecod / 2`, Table 4.13.
const AC3_RATES: [u32; 19] = [
    32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640,
];

/// `syncinfo` and `bsi`, §4.4.1 and §4.4.2.
fn ac3_frame(frame: &[u8]) -> Option<DolbyFrame> {
    let mut bits = Bits::new(frame.get(4..)?);
    let sample_rate = bits.read(2)?;
    let code = bits.read(6)?;
    let rate = *AC3_RATES.get(code as usize / 2)?;
    // 16-bit words a frame at 48, 44.1 and 32 kHz.
    let words = match sample_rate {
        0 => rate * 2,
        1 => rate * 320 / 147 + (code & 1),
        2 => rate * 3,
        _ => return None,
    };
    bits.skip(8)?;
    let acmod = bits.read(3)?;
    if acmod & 1 != 0 && acmod != 1 {
        bits.skip(2)?;
    }
    if acmod & 4 != 0 {
        bits.skip(2)?;
    }
    if acmod == 2 {
        bits.skip(2)?;
    }
    let lfe = bits.flag()?;
    Some(DolbyFrame {
        size: words as usize * 2,
        independent: true,
        substream: 0,
        locations: acmod_locations(acmod, lfe),
        atmos: None,
        cut: false,
    })
}

/// E-AC-3's `bsi` through `addbsi`, §E.1.2.2; Annex H's JOC flag is `addbsi`'s first
/// byte's low bit.
fn eac3_frame(frame: &[u8]) -> Option<DolbyFrame> {
    let mut bits = Bits::new(frame.get(2..)?);
    let kind = bits.read(2)?;
    let substream = bits.read(3)?;
    let size = (bits.read(11)? as usize + 1) * 2;
    let independent = match kind {
        0 | 2 => true,
        1 => false,
        _ => return None,
    };
    let reduced_rate = bits.read(2)? == 3;
    let blocks = if reduced_rate {
        bits.skip(2)?;
        6
    } else {
        [1, 2, 3, 6][bits.read(2)? as usize]
    };
    let acmod = bits.read(3)?;
    let lfe = bits.flag()?;
    let locations = acmod_locations(acmod, lfe);
    let header = DolbyFrame {
        size,
        independent,
        substream,
        locations,
        atmos: None,
        cut: true,
    };
    // Past the channels the header may run out; what it stated stands.
    let rest = |bits: &mut Bits<'_>| -> Option<(u16, bool)> {
        let mut locations = locations;
        // `bsid`, then each program's `dialnorm` and `compr`.
        bits.skip(5)?;
        let programs = if acmod == 0 { 2 } else { 1 };
        for _ in 0..programs {
            bits.skip(5)?;
            if bits.flag()? {
                bits.skip(8)?;
            }
        }
        if kind == 1 && bits.flag()? {
            // `chanmap`'s first bit is location 0.
            locations = (bits.read(16)? as u16).reverse_bits();
        }
        if bits.flag()? {
            if acmod > 2 {
                bits.skip(2)?;
            }
            if acmod & 1 != 0 && acmod > 2 {
                bits.skip(6)?;
            }
            if acmod & 4 != 0 {
                bits.skip(6)?;
            }
            if lfe && bits.flag()? {
                bits.skip(5)?;
            }
            if kind == 0 {
                for _ in 0..programs {
                    if bits.flag()? {
                        bits.skip(6)?;
                    }
                }
                if bits.flag()? {
                    bits.skip(6)?;
                }
                match bits.read(2)? {
                    1 => bits.skip(5)?,
                    2 => bits.skip(12)?,
                    3 => {
                        let bytes = bits.read(5)? as usize + 2;
                        bits.skip(bytes * 8)?;
                    }
                    _ => {}
                }
                if acmod < 2 {
                    for _ in 0..programs {
                        if bits.flag()? {
                            bits.skip(14)?;
                        }
                    }
                }
                if bits.flag()? {
                    for _ in 0..blocks {
                        if blocks == 1 || bits.flag()? {
                            bits.skip(5)?;
                        }
                    }
                }
            }
        }
        if bits.flag()? {
            bits.skip(5)?;
            if acmod == 2 {
                bits.skip(4)?;
            }
            if acmod >= 6 {
                bits.skip(2)?;
            }
            for _ in 0..programs {
                if bits.flag()? {
                    bits.skip(8)?;
                }
            }
            if !reduced_rate {
                bits.skip(1)?;
            }
        }
        if kind == 0 && blocks != 6 {
            bits.skip(1)?;
        }
        if kind == 2 && (blocks == 6 || bits.flag()?) {
            bits.skip(6)?;
        }
        let atmos = if bits.flag()? {
            bits.skip(6)?;
            bits.skip(7)?;
            bits.flag()?
        } else {
            false
        };
        Some((locations, atmos))
    };
    Some(match rest(&mut bits) {
        Some((locations, atmos)) => DolbyFrame {
            locations,
            atmos: Some(atmos),
            cut: false,
            ..header
        },
        None => header,
    })
}

const DTS_CORE: u32 = 0x7FFE_8001;
const DTS_SUBSTREAM: u32 = 0x6458_2025;
const DTS_XLL: u32 = 0x41A2_9547;
const DTS_XBR: u32 = 0x655E_315E;
const DTS_X96: u32 = 0x1D95_F262;
const DTS_XXCH: u32 = 0x4700_4A03;
const DTS_LBR: u32 = 0x0A80_1921;
/// DTS:X's mark in a lossless frame, and its IMAX variant whose low bit varies.
const DTS_X: u32 = 0x0200_0850;
const DTS_X_IMAX: u32 = 0xF140_00D0;

fn be32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(*data.get(at..)?.first_chunk::<4>()?))
}

/// A core frame's channels and size, then the extension substream after it; or an
/// extension substream alone, as DTS Express and some DTS-HD MA streams are.
fn dts(data: &[u8]) -> AudioFrame {
    let Some(start) = (0..data.len().saturating_sub(4))
        .find(|&at| matches!(be32(data, at), Some(DTS_CORE | DTS_SUBSTREAM)))
    else {
        return AudioFrame::default();
    };
    let mut core_channels = None;
    let mut substream_at = start;
    if be32(data, start) == Some(DTS_CORE) {
        let Some((channels, size)) = data.get(start..).and_then(dts_core) else {
            return AudioFrame::default();
        };
        core_channels = channels;
        substream_at = start + size;
    }
    let substream = data
        .get(substream_at..)
        .filter(|rest| be32(rest, 0) == Some(DTS_SUBSTREAM))
        .and_then(dts_substream);
    match substream {
        Some((codec, channels)) => AudioFrame {
            codec: Some(codec),
            channels,
            atmos: None,
        },
        None if substream_at > start => AudioFrame {
            codec: Some(Audio::Dts),
            channels: core_channels,
            atmos: None,
        },
        None => AudioFrame::default(),
    }
}

/// The core frame header, §5.3.1: its channels (`None` where an extension it does not
/// count adds some) and its size.
fn dts_core(frame: &[u8]) -> Option<(Option<u8>, usize)> {
    const AMODE: [u8; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];
    let mut bits = Bits::new(frame.get(4..)?);
    bits.skip(1 + 5 + 1 + 7)?;
    let size = bits.read(14)? as usize + 1;
    if size < 96 {
        return None;
    }
    let amode = bits.read(6)?;
    bits.skip(4 + 5 + 1 + 1 + 1 + 1 + 1)?;
    let extension = bits.read(3)?;
    let extended = bits.flag()?;
    bits.skip(1)?;
    let lfe = match bits.read(2)? {
        0 => 0,
        1 | 2 => 1,
        _ => return Some((None, size)),
    };
    let added = match (extended, extension) {
        (false, _) | (true, 2) => Some(0),
        // XCh: a rear center, as DTS-ES 6.1 carries it.
        (true, 0) => Some(1),
        _ => None,
    };
    let channels = AMODE
        .get(amode as usize)
        .zip(added)
        .map(|(full, added)| full + added + lfe);
    Some((channels, size))
}

/// The extension substream's header, §7.5: its kind by the components its first asset
/// holds, and that asset's channels where its static fields state them.
fn dts_substream(frame: &[u8]) -> Option<(Audio, Option<u8>)> {
    let mut bits = Bits::new(frame.get(4..)?);
    bits.skip(8)?;
    let index = bits.read(2)?;
    let wide = bits.flag()?;
    let header_size = bits.read(if wide { 12 } else { 8 })? as usize + 1;
    let size_bits = if wide { 20 } else { 16 };
    let frame_size = bits.read(size_bits)? as usize + 1;
    let static_fields = bits.flag()?;
    let mut assets = 1;
    if static_fields {
        bits.skip(2 + 3)?;
        if bits.flag()? {
            bits.skip(36)?;
        }
        let presentations = bits.read(3)? + 1;
        assets = bits.read(3)? + 1;
        let mut masks = Vec::new();
        for _ in 0..presentations {
            masks.push(bits.read(index + 1)?);
        }
        for mask in masks {
            bits.skip(mask.count_ones() as usize * 8)?;
        }
        if bits.flag()? {
            bits.skip(2)?;
            let mask_bits = (bits.read(2)? as usize + 1) * 4;
            let configs = bits.read(2)? as usize + 1;
            bits.skip(mask_bits * configs)?;
        }
    }
    let first_size = bits.read(size_bits)? as usize + 1;
    for _ in 1..assets {
        bits.skip(size_bits as usize)?;
    }
    let mut channels = None;
    if static_fields {
        bits.skip(9 + 3)?;
        if bits.flag()? {
            bits.skip(4)?;
        }
        if bits.flag()? {
            bits.skip(24)?;
        }
        if bits.flag()? {
            let bytes = bits.read(10)? as usize + 1;
            bits.skip(bytes * 8)?;
        }
        bits.skip(5 + 4)?;
        channels = u8::try_from(bits.read(8)? + 1).ok();
    }
    let end = header_size
        .checked_add(first_size)?
        .min(frame_size)
        .min(frame.len());
    let asset = frame.get(header_size..end)?;
    let has = |sync: u32| (0..asset.len()).find(|&at| be32(asset, at) == Some(sync));
    let codec = if let Some(lossless) = has(DTS_XLL) {
        let x = (lossless..asset.len()).step_by(4).any(|at| {
            be32(asset, at).is_some_and(|word| word == DTS_X || word >> 1 == DTS_X_IMAX >> 1)
        });
        if x { Audio::DtsX } else { Audio::DtsHdMa }
    } else if [DTS_XBR, DTS_X96, DTS_XXCH]
        .into_iter()
        .any(|sync| has(sync).is_some())
    {
        Audio::DtsHdHra
    } else if has(DTS_LBR).is_some() {
        Audio::DtsExpress
    } else {
        Audio::DtsHd
    };
    Some((codec, channels))
}

/// TrueHD's major sync and its signature.
const TRUEHD_SYNC: [u8; 4] = [0xF8, 0x72, 0x6F, 0xBA];
const TRUEHD_SIGNATURE: [u8; 2] = [0xB7, 0x52];

/// The first major sync: its 8-channel presentation's assignment, else its 6-channel one's,
/// and the 16-channel presentation that `substream_info`'s high bit marks, which is Atmos.
fn truehd(data: &[u8]) -> AudioFrame {
    // Channels each assignment bit adds: L/R, C, LFE, Ls/Rs, Lvh/Rvh, Lc/Rc, Lrs/Rrs, Cs,
    // Ts, Lsd/Rsd, Lw/Rw, Cvh, LFE2.
    const ADDED: [u8; 13] = [2, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1];
    let Some(sync) = (0..data.len()).find(|&at| {
        data.get(at..).is_some_and(|rest| {
            rest.starts_with(&TRUEHD_SYNC) && rest.get(8..10) == Some(&TRUEHD_SIGNATURE[..])
        })
    }) else {
        return AudioFrame::default();
    };
    let (Some(format), Some(&substreams)) = (be32(data, sync + 4), data.get(sync + 17)) else {
        return AudioFrame::default();
    };
    let count = |assignment: u32| -> u8 {
        (ADDED.iter().enumerate())
            .filter(|(bit, _)| assignment & (1 << bit) != 0)
            .map(|(_, added)| added)
            .sum()
    };
    let eight = format & 0x1FFF;
    let six = (format >> 15) & 0x1F;
    let channels = match (eight, six) {
        (0, 0) => None,
        (0, six) => Some(count(six)),
        (eight, _) => Some(count(eight)),
    };
    AudioFrame {
        codec: None,
        channels,
        atmos: Some(substreams & 0x80 != 0),
    }
}

/// Builds first frames for tests, from the specifications' bit layouts.
#[cfg(any(test, feature = "testing"))]
pub mod build {
    use crate::process::sequence_header::build::Writer;

    /// An AC-3 frame at 48 kHz and 448 kbit/s of `acmod` and `lfe`.
    pub fn ac3(acmod: u32, lfe: bool) -> Vec<u8> {
        let mut w = Writer::default();
        w.put(16, 0x0B77);
        w.put(16, 0);
        w.put(2, 0);
        w.put(6, 30);
        w.put(5, 8);
        w.put(3, 0);
        w.put(3, acmod);
        if acmod & 1 != 0 && acmod != 1 {
            w.put(2, 0);
        }
        if acmod & 4 != 0 {
            w.put(2, 0);
        }
        if acmod == 2 {
            w.put(2, 0);
        }
        w.put(1, u32::from(lfe));
        let mut frame = w.bytes();
        frame.resize(448 * 4, 0);
        frame
    }

    /// An E-AC-3 frame of six blocks at 48 kHz: independent (`chanmap` `None`) with Atmos's
    /// JOC flag in `addbsi` when `atmos`, or dependent with `chanmap`.
    pub fn eac3(acmod: u32, lfe: bool, chanmap: Option<u16>, atmos: bool) -> Vec<u8> {
        const SIZE: u32 = 512;
        let mut w = Writer::default();
        w.put(16, 0x0B77);
        w.put(2, if chanmap.is_some() { 1 } else { 0 });
        w.put(3, 0);
        w.put(11, SIZE / 2 - 1);
        w.put(2, 0);
        w.put(2, 3);
        w.put(3, acmod);
        w.put(1, u32::from(lfe));
        w.put(5, 16);
        w.put(5, 31);
        w.put(1, 0);
        if acmod == 0 {
            w.put(5, 31);
            w.put(1, 0);
        }
        if let Some(chanmap) = chanmap {
            w.put(1, 1);
            w.put(16, u32::from(chanmap));
        }
        // Mixing metadata with a mix definition of 5 bits, informational metadata.
        w.put(1, 1);
        if acmod > 2 {
            w.put(2, 0);
        }
        if acmod & 1 != 0 && acmod > 2 {
            w.put(6, 0);
        }
        if acmod & 4 != 0 {
            w.put(6, 0);
        }
        if lfe {
            w.put(1, 0);
        }
        if chanmap.is_none() {
            w.put(1, 0);
            if acmod == 0 {
                w.put(1, 0);
            }
            w.put(1, 0);
            w.put(2, 1);
            w.put(5, 0);
            if acmod < 2 {
                w.put(1 + u32::from(acmod == 0), 0);
            }
            w.put(1, 0);
        }
        w.put(1, 1);
        w.put(3, 0);
        w.put(2, 0);
        if acmod == 2 {
            w.put(4, 0);
        }
        if acmod >= 6 {
            w.put(2, 0);
        }
        w.put(1, 0);
        if acmod == 0 {
            w.put(1, 0);
        }
        w.put(1, 0);
        // addbsi: one byte past its length, then the complexity index.
        w.put(1, 1);
        w.put(6, 1);
        w.put(8, u32::from(atmos));
        w.put(8, 16);
        let mut frame = w.bytes();
        frame.resize(SIZE as usize, 0);
        frame
    }

    /// A DTS core frame of `amode` with an LFE, then an extension substream with static
    /// fields stating `channels` whose one asset holds `components`, each a sync word and
    /// its body.
    pub fn dts(amode: u32, substream: Option<(u32, &[&[u8]])>) -> Vec<u8> {
        const CORE: u32 = 1024;
        let mut w = Writer::default();
        w.put(32, 0x7FFE_8001);
        w.put(1, 1);
        w.put(5, 31);
        w.put(1, 0);
        w.put(7, 15);
        w.put(14, CORE - 1);
        w.put(6, amode);
        w.put(4, 13);
        w.put(5, 24);
        w.put(10, 0);
        w.put(2, 1);
        let mut frame = w.bytes();
        frame.resize(CORE as usize, 0);
        if let Some((channels, components)) = substream {
            frame.extend(dts_substream(channels, components));
        }
        frame
    }

    /// A lossless (XLL) component, with DTS:X's mark when `dts_x`.
    pub fn xll(dts_x: bool) -> Vec<u8> {
        let mut component = [&0x41A2_9547u32.to_be_bytes()[..], &[0; 60]].concat();
        if dts_x {
            component.extend(0x0200_0850u32.to_be_bytes());
            component.extend([0; 8]);
        }
        component
    }

    /// A resolution-enhancement (XBR) component, as DTS-HD High Resolution carries.
    pub fn xbr() -> Vec<u8> {
        [&0x655E_315Eu32.to_be_bytes()[..], &[0; 60]].concat()
    }

    /// An extension substream alone, as [`dts`] writes it after its core.
    pub fn dts_substream(channels: u32, components: &[&[u8]]) -> Vec<u8> {
        let asset: Vec<u8> = components.concat();
        let mut w = Writer::default();
        w.put(32, 0x6458_2025);
        w.put(8, 0);
        w.put(2, 0);
        w.put(1, 0);
        let header_size = 32;
        w.put(8, header_size - 1);
        let frame = header_size as usize + asset.len();
        w.put(16, frame as u32 - 1);
        // Static fields: one presentation of one asset, no mixing metadata.
        w.put(1, 1);
        w.put(2, 0);
        w.put(3, 0);
        w.put(1, 0);
        w.put(3, 0);
        w.put(3, 0);
        w.put(1, 1);
        w.put(8, 1);
        w.put(1, 0);
        w.put(16, asset.len() as u32 - 1);
        // The asset's descriptor: its size and index, no type, language or text.
        w.put(9, 20);
        w.put(3, 0);
        w.put(3, 0);
        w.put(5, 23);
        w.put(4, 8);
        w.put(8, channels - 1);
        let mut out = w.bytes();
        out.resize(header_size as usize, 0);
        out.extend(asset);
        out
    }

    /// A TrueHD access unit with a major sync stating `eight` (the 8-channel presentation's
    /// assignment) and, when `atmos`, the 16-channel presentation.
    pub fn truehd(eight: u32, atmos: bool) -> Vec<u8> {
        let mut unit = vec![0xF0, 0x40, 0, 0];
        unit.extend([0xF8, 0x72, 0x6F, 0xBA]);
        // 48 kHz; the 6-channel presentation 5.1.
        let format = (0b0010 << 28) | (0b01111 << 15) | eight;
        unit.extend(format.to_be_bytes());
        unit.extend([0xB7, 0x52, 0, 0, 0, 0, 0x80, 0]);
        unit.push(if atmos { 0x40 } else { 0x30 });
        unit.push(if atmos { 0x80 } else { 0 });
        unit.resize(128, 0);
        unit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac3_and_eac3_state_their_channels() {
        let five_one = build::ac3(7, true);
        assert_eq!(dolby_digital(&five_one).channels, Some(6));
        assert_eq!(dolby_digital(&build::ac3(2, false)).channels, Some(2));
        // Blu-ray's 7.1: an AC-3 5.1 core and a dependent substream adding Lrs/Rrs.
        let seven_one = [five_one, build::eac3(2, false, Some(1 << (15 - 6)), false)].concat();
        assert_eq!(dolby_digital(&seven_one).channels, Some(8));
    }

    /// Mutation: the JOC flag read from `addbsi`'s first bit: Atmos reads false.
    #[test]
    fn an_eac3_frame_states_atmos_by_its_joc_flag() {
        let atmos = build::eac3(7, true, None, true);
        assert_eq!(
            dolby_digital(&atmos),
            AudioFrame {
                codec: None,
                channels: Some(6),
                atmos: Some(true)
            }
        );
        assert_eq!(
            dolby_digital(&build::eac3(7, true, None, false)).atmos,
            Some(false)
        );
    }

    /// Mutation: the X sync word not looked for: DTS:X reads DTS-HD MA.
    #[test]
    fn a_dts_frame_states_its_kind_and_channels() {
        let (xll, x, xbr) = (build::xll(false), build::xll(true), build::xbr());
        let cases = [
            (build::dts(9, None), Audio::Dts, Some(6)),
            (build::dts(9, Some((8, &[&xll]))), Audio::DtsHdMa, Some(8)),
            (build::dts(9, Some((8, &[&x]))), Audio::DtsX, Some(8)),
            (build::dts(9, Some((6, &[&xbr]))), Audio::DtsHdHra, Some(6)),
            (build::dts_substream(8, &[&xll]), Audio::DtsHdMa, Some(8)),
        ];
        for (frame, codec, channels) in cases {
            let read = dts(&frame);
            assert_eq!((read.codec, read.channels), (Some(codec), channels));
        }
    }

    /// Mutation: Atmos read from `substream_info`'s low bit: reads false.
    #[test]
    fn a_truehd_major_sync_states_channels_and_atmos() {
        // L/R, C, LFE, Ls/Rs, Lrs/Rrs: 7.1.
        let seven_one = 0b100_1111;
        assert_eq!(
            truehd(&build::truehd(seven_one, true)),
            AudioFrame {
                codec: None,
                channels: Some(8),
                atmos: Some(true)
            }
        );
        assert_eq!(truehd(&build::truehd(0, false)).channels, Some(6));
        assert_eq!(truehd(&build::truehd(seven_one, false)).atmos, Some(false));
    }

    /// A reader never trusts a length it read: every cut of every frame reads without panic.
    #[test]
    fn cut_frames_never_panic() {
        let xll = build::xll(true);
        let frames = [
            [
                build::ac3(7, true),
                build::eac3(2, false, Some(0x0200), false),
            ]
            .concat(),
            [
                build::eac3(7, true, None, false),
                build::eac3(2, false, Some(0x0200), true),
            ]
            .concat(),
            build::dts(9, Some((8, &[&xll]))),
            build::truehd(0x4F, true),
        ];
        for frame in frames {
            for end in 0..frame.len() {
                for codec in [Audio::Eac3, Audio::Dts, Audio::TrueHd] {
                    let _ = read(Some(codec), &frame[..end]);
                }
            }
            let mut hostile = frame.clone();
            for byte in hostile.iter_mut().skip(4) {
                *byte = 0xFF;
            }
            let _ = read(Some(Audio::Dts), &hostile);
            let _ = read(Some(Audio::Eac3), &hostile);
        }
    }
}
