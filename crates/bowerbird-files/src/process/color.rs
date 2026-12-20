//! A video track's dynamic range from what its headers state: the container's transfer
//! characteristics (ITU-T H.273) and Dolby Vision configuration record, the video
//! stream's own sequence header or a codec that carries 8 bits, and its first frame.

use bowerbird_core::Hdr;
use bowerbird_core::plugin::Color;

use crate::process::first_frame::FrameColor;

/// The Dolby Vision configuration record's box names, as Matroska's `BlockAddIDType` too.
pub(crate) const DOLBY_VISION: [&[u8; 4]; 3] = [b"dvcC", b"dvvC", b"dvwC"];

/// What a video stream's sequence header states; each `None` when it does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StreamColor {
    /// ITU-T H.273 transfer characteristics, as the VUI or color config states them.
    pub transfer: Option<u8>,
    /// Bits per luma sample.
    pub bits: Option<u8>,
    /// A sequence header parsed through its color description, so an absent transfer is
    /// one it does not state, not one past where the parse stopped.
    pub read: bool,
}

impl StreamColor {
    /// A codec that carries no more than 8 bits: MPEG-1/2, MPEG-4 part 2, VC-1, VP9
    /// profiles 0 and 1.
    pub const EIGHT_BITS: Self = Self {
        transfer: None,
        bits: Some(8),
        read: false,
    };

    /// Each fact `self` leaves unstated taken from `other`.
    pub fn or(self, other: Self) -> Self {
        Self {
            transfer: self.transfer.or(other.transfer),
            bits: self.bits.or(other.bits),
            read: self.read || other.read,
        }
    }
}

/// The Video for Windows and AVI codes of MPEG-4 part 2, VC-1 and MPEG-2 encoders, which
/// carry 8 bits.
const EIGHT_BIT_FOURCC: [&[u8; 4]; 9] = [
    b"XVID", b"DIVX", b"DX50", b"DIV3", b"FMP4", b"MP4V", b"WVC1", b"WMV3", b"MPG2",
];

/// Whether the codec a FourCC names carries no more than 8 bits; case is ignored.
pub(crate) fn eight_bit_fourcc(fourcc: &[u8]) -> bool {
    EIGHT_BIT_FOURCC
        .iter()
        .any(|code| code.eq_ignore_ascii_case(fourcc))
}

/// `None` when what was read says nothing. The container's transfer wins over the
/// stream's, and the first frame's HDR alternative transfer over both (BEHAVIORS 8.1).
/// `frame` is `None` when the first frame was not read: then a silent stream of 10 bits is
/// not known, since the frame alone may carry HDR10+ or an RPU.
pub(crate) fn color(
    transfer: Option<u64>,
    dolby_vision: Option<&[u8]>,
    stream: StreamColor,
    frame: Option<FrameColor>,
) -> Option<Color> {
    let frame_read = frame.is_some();
    let frame = frame.unwrap_or_default();
    let from_transfer = reading(frame.alternative_transfer.map(u64::from))
        .filter(Option::is_some)
        .or_else(|| reading(transfer))
        .or_else(|| reading(stream.transfer.map(u64::from)))
        // HDR10, HLG and Dolby Vision all need 10 bits or more.
        .or_else(|| (stream.bits == Some(8)).then_some(None));
    // HDR10+ metadata rides on PQ alone; a stated transfer that is not PQ wins over it.
    let plus = |base: Option<Hdr>| match base {
        Some(Hdr::Hdr10) if frame.hdr10_plus => Some(Hdr::Hdr10Plus),
        base => base,
    };
    let with_plus = match from_transfer {
        None if frame.hdr10_plus => Some(Some(Hdr::Hdr10Plus)),
        known => known.map(plus),
    };
    // An RPU with no record says nothing of the base: an empty record.
    let Some(record) = dolby_vision.or(frame.dolby_vision.then_some(&[][..])) else {
        // A player shows a stream whose sequence header and first frame state no transfer,
        // no HDR10+ and no Dolby Vision as SDR (#2625).
        let silent = with_plus.is_none() && frame_read && stream.read;
        return with_plus.or(silent.then_some(None)).map(|hdr| Color {
            dolby_vision: false,
            hdr,
            silent,
        });
    };
    // The base layer's signal compatibility, the high nibble of the fifth byte.
    let base = match record.get(4).map(|byte| byte >> 4) {
        Some(1 | 6) => plus(Some(Hdr::Hdr10)),
        Some(4) => Some(Hdr::Hlg),
        Some(0 | 2) => None,
        _ => with_plus.flatten(),
    };
    Some(Color {
        dolby_vision: true,
        hdr: base,
        silent: false,
    })
}

/// `Some(None)` for a transfer that proves no HDR.
fn reading(transfer: Option<u64>) -> Option<Option<Hdr>> {
    match transfer {
        Some(16) => Some(Some(Hdr::Hdr10)),
        Some(18) => Some(Some(Hdr::Hlg)),
        // BT.709, BT.470, BT.601, SMPTE 240M, sRGB, BT.2020 at 10 and 12 bits.
        Some(1 | 4..=7 | 13..=15) => Some(None),
        _ => None,
    }
}
