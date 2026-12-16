//! A video track's dynamic range from what Matroska and MP4 headers both carry: the
//! transfer characteristics (ITU-T H.273) and the Dolby Vision configuration record.

use bowerbird_core::Hdr;
use bowerbird_core::plugin::Color;

/// The Dolby Vision configuration record's box names, as Matroska's `BlockAddIDType` too.
pub(crate) const DOLBY_VISION: [&[u8; 4]; 3] = [b"dvcC", b"dvvC", b"dvwC"];

/// `None` when neither the transfer nor a Dolby Vision record says anything: an unspecified
/// transfer is unknown, never SDR.
pub(crate) fn color(transfer: Option<u64>, dolby_vision: Option<&[u8]>) -> Option<Color> {
    let from_transfer = match transfer {
        Some(16) => Some(Some(Hdr::Hdr10)),
        Some(18) => Some(Some(Hdr::Hlg)),
        // BT.709, BT.470, BT.601, SMPTE 240M, sRGB, BT.2020 at 10 and 12 bits.
        Some(1 | 4..=7 | 13..=15) => Some(None),
        _ => None,
    };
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
