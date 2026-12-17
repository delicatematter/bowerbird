//! A video track's dynamic range from what its headers state: the container's transfer
//! characteristics (ITU-T H.273) and Dolby Vision configuration record, and the video
//! stream's own sequence header.

use bowerbird_core::Hdr;
use bowerbird_core::plugin::Color;

/// The Dolby Vision configuration record's box names, as Matroska's `BlockAddIDType` too.
pub(crate) const DOLBY_VISION: [&[u8; 4]; 3] = [b"dvcC", b"dvvC", b"dvwC"];

/// What a video stream's sequence header states; each `None` when it does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StreamColor {
    /// ITU-T H.273 transfer characteristics, as the VUI or color config states them.
    pub transfer: Option<u8>,
    /// Bits per luma sample.
    pub bits: Option<u8>,
}

/// `None` when nothing stated says anything: an unspecified transfer is unknown, never
/// SDR. The container's transfer wins over the stream's (BEHAVIORS 8.1).
pub(crate) fn color(
    transfer: Option<u64>,
    dolby_vision: Option<&[u8]>,
    stream: StreamColor,
) -> Option<Color> {
    let from_transfer = reading(transfer)
        .or_else(|| reading(stream.transfer.map(u64::from)))
        // HDR10, HLG and Dolby Vision all need 10 bits or more.
        .or_else(|| (stream.bits == Some(8)).then_some(None));
    let Some(record) = dolby_vision else {
        return from_transfer.map(|hdr| Color {
            dolby_vision: false,
            hdr,
        });
    };
    // The base layer's signal compatibility, the high nibble of the fifth byte.
    let base = match record.get(4).map(|byte| byte >> 4) {
        Some(1 | 6) => Some(Hdr::Hdr10),
        Some(4) => Some(Hdr::Hlg),
        Some(0 | 2) => None,
        _ => from_transfer.flatten(),
    };
    Some(Color {
        dolby_vision: true,
        hdr: base,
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
