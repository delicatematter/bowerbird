//! Matroska and MP4 heads built byte by byte, for tests that read a video's color: muxers
//! write a Dolby Vision record only when one comes in.

// Public so the `testing` feature's lib build does not flag builders only unit tests call.
pub use crate::sequence_header::build as sequence_header;
use crate::sequence_header::build::{Hevc, hvcc};

/// One video track.
#[derive(Debug, Clone, Copy)]
pub struct Video {
    pub seconds: u32,
    pub width: u16,
    pub height: u16,
    /// ITU-T H.273 transfer characteristics: 1 BT.709, 16 PQ, 18 HLG. `None` writes no
    /// Colour element or `colr` box.
    pub transfer: Option<u16>,
    /// A Dolby Vision profile 8 record with this base-layer compatibility id: 1 HDR10,
    /// 2 SDR, 4 HLG; 0 no compatible base.
    pub dolby_vision: Option<u8>,
    /// The HEVC sequence header the track's configuration record carries: Matroska's
    /// CodecPrivate, MP4's `hvcC`. `None` writes no record.
    pub hevc: Option<Hevc>,
}

impl Video {
    /// A 4K film of two hours with no color in its headers.
    pub fn uhd() -> Self {
        Self {
            seconds: 2 * 3600,
            width: 3840,
            height: 2160,
            transfer: None,
            dolby_vision: None,
            hevc: None,
        }
    }
}

fn record(compatibility: u8) -> Vec<u8> {
    // Version 1.0, profile 8, level 6, RPU and base layer present.
    let mut record = vec![1, 0, 8 << 1, (6 << 3) | 0b101, compatibility << 4];
    record.resize(24, 0);
    record
}

fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_vec();
    // An 8-byte size.
    bytes.push(0x01);
    bytes.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    bytes.extend_from_slice(body);
    bytes
}

/// EBML header, then a Segment of Info and Tracks.
pub fn matroska(video: Video) -> Vec<u8> {
    let millis = f64::from(video.seconds) * 1000.0;
    let info = element(
        &[0x15, 0x49, 0xA9, 0x66],
        &element(&[0x44, 0x89], &millis.to_be_bytes()),
    );
    let mut settings = [
        element(&[0xB0], &video.width.to_be_bytes()),
        element(&[0xBA], &video.height.to_be_bytes()),
    ]
    .concat();
    if let Some(transfer) = video.transfer {
        let transfer = element(&[0x55, 0xBA], &transfer.to_be_bytes());
        settings.extend(element(&[0x55, 0xB0], &transfer));
    }
    let mut entry = [element(&[0xD7], &[1]), element(&[0x83], &[1])].concat();
    if let Some(sps) = video.hevc {
        entry.extend(element(&[0x86], b"V_MPEGH/ISO/HEVC"));
        entry.extend(element(&[0x63, 0xA2], &hvcc(sps)));
    }
    entry.extend(element(&[0xE0], &settings));
    if let Some(compatibility) = video.dolby_vision {
        let mapping = [
            element(&[0x41, 0xE7], b"dvcC"),
            element(&[0x41, 0xED], &record(compatibility)),
        ]
        .concat();
        entry.extend(element(&[0x41, 0xE4], &mapping));
    }
    let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &entry));
    [
        element(
            &[0x1A, 0x45, 0xDF, 0xA3],
            &element(&[0x42, 0x82], b"matroska"),
        ),
        element(&[0x18, 0x53, 0x80, 0x67], &[info, tracks].concat()),
    ]
    .concat()
}

fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let size = u32::try_from(body.len() + 8).unwrap_or(u32::MAX);
    [&size.to_be_bytes()[..], kind, body].concat()
}

/// `ftyp`, then a `moov` of `mvhd` and one HEVC track.
pub fn mp4(video: Video) -> Vec<u8> {
    let mut mvhd = vec![0; 100];
    mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
    mvhd[16..20].copy_from_slice(&(video.seconds * 1000).to_be_bytes());
    let mut tkhd = vec![0; 84];
    tkhd[76..80].copy_from_slice(&(u32::from(video.width) << 16).to_be_bytes());
    tkhd[80..84].copy_from_slice(&(u32::from(video.height) << 16).to_be_bytes());
    let mut hdlr = vec![0; 25];
    hdlr[8..12].copy_from_slice(b"vide");
    let mut entry = vec![0; 78];
    entry[24..26].copy_from_slice(&video.width.to_be_bytes());
    entry[26..28].copy_from_slice(&video.height.to_be_bytes());
    if let Some(transfer) = video.transfer {
        let colr = [
            &b"nclx"[..],
            &9u16.to_be_bytes(),
            &transfer.to_be_bytes(),
            &9u16.to_be_bytes(),
            &[0x80],
        ]
        .concat();
        entry.extend(mp4_box(b"colr", &colr));
    }
    if let Some(sps) = video.hevc {
        entry.extend(mp4_box(b"hvcC", &hvcc(sps)));
    }
    if let Some(compatibility) = video.dolby_vision {
        entry.extend(mp4_box(b"dvcC", &record(compatibility)));
    }
    let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &mp4_box(b"hvc1", &entry)].concat();
    let stbl = mp4_box(b"stbl", &mp4_box(b"stsd", &stsd));
    let mdia = [mp4_box(b"hdlr", &hdlr), mp4_box(b"minf", &stbl)].concat();
    let trak = [mp4_box(b"tkhd", &tkhd), mp4_box(b"mdia", &mdia)].concat();
    let moov = [mp4_box(b"mvhd", &mvhd), mp4_box(b"trak", &trak)].concat();
    [
        mp4_box(b"ftyp", b"isom\0\0\x02\0isom"),
        mp4_box(b"moov", &moov),
    ]
    .concat()
}
